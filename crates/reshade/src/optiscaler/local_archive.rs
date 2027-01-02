//! Local OptiScaler archive import and shared archive-staging helper.
//!
//! Installing from a local `.7z` or `.zip` archive is 100% offline: it never
//! queries GitHub or downloads remote companions. Any companion DLLs bundled
//! inside the user's archive (`nvapi64.dll` / `fakenvapi.dll` / `fakenvapi.ini`)
//! are staged when `GpuDriverMode::MesaAuto` is selected; remote-only
//! companions (`OptiPatcher`, `ANR FG`) are skipped cleanly without network
//! traffic.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_core_io::json_store;

use super::anr_fg::{
    AnrFgStageCtx, is_tracked_unmodified_file, patch_kept_anr_fg_ini, stage_anr_fg_for_install,
    stage_fakenvapi_for_install,
};
use super::ini::{
    PatchOptions, has_asi_plugins, patch_fakenvapi_ini_for_config,
    patch_optiscaler_ini_with_options,
};
use super::{
    GpuDriverMode, OptiscalerConfig, StagingDir, collect_files, detect_target, extract_archive,
    is_setup_script, read_small_text, unwrap_single_root, verify_x64_pe,
};
use crate::detect::Detection;
use crate::install::Step;
use crate::journal::{self, Existing, Manifest, ModSource, StagedFile, sha256_file_with_size};
use crate::layer::GraphicsMod;
use crate::{Api, ReshadeError, pe};

/// Maximum accepted size for a user-selected local OptiScaler archive (256 MiB).
pub const MAX_LOCAL_ARCHIVE_BYTES: u64 = 256 << 20;

/// Request to install OptiScaler from a local `.7z` or `.zip` build archive
/// with zero outbound network requests.
#[derive(Debug, Clone)]
pub struct LocalOptiscalerArchiveRequest {
    pub archive_path: PathBuf,
    pub game_root: PathBuf,
    pub configured_exe: Option<PathBuf>,
    pub chosen_exe: Option<PathBuf>,
    pub config: OptiscalerConfig,
    pub journal: PathBuf,
    pub cache: PathBuf,
    pub previous: Option<Manifest>,
    pub overwrite_proxy: bool,
    pub default_shortcut_key: Option<String>,
}

pub(super) struct StageArchiveInput {
    pub optiscaler_archive: PathBuf,
    pub found: Detection,
    pub version: String,
    pub source: ModSource,
    pub config: OptiscalerConfig,
    pub previous_in_dir: Option<Manifest>,
    pub overwrite_proxy: bool,
    pub default_shortcut_key: Option<String>,
    pub journal_path: PathBuf,
    pub cache: PathBuf,
    pub fakenvapi_archive: Option<PathBuf>,
    pub optipatcher_file: Option<PathBuf>,
    pub anr_fg_archive: Option<PathBuf>,
    /// True when installing from a local archive without remote companions:
    /// stages bundled FakeNVAPI directly if present inside the archive.
    pub stage_bundled_fakenvapi: bool,
}

struct ExtractedArchiveLayout {
    dll_src: PathBuf,
    optiscaler_ini: Option<PathBuf>,
    bundled_fakenvapi_dll: Option<(String, PathBuf)>,
    bundled_fakenvapi_ini: Option<PathBuf>,
    extra_files: Vec<(PathBuf, PathBuf)>,
}

fn extract_archive_layout(
    archive: &Path,
    staging_root: &Path,
    cancel: &CancellationToken,
) -> Result<ExtractedArchiveLayout> {
    let opti_stage = staging_root.join("optiscaler");
    extract_archive(archive, &opti_stage, cancel)?;
    let opti_root = unwrap_single_root(&opti_stage);
    let opti_files = collect_files(&opti_root)?;

    let mut optiscaler_dll: Option<PathBuf> = None;
    let mut optiscaler_ini: Option<PathBuf> = None;
    let mut bundled_fakenvapi_dll: Option<(String, PathBuf)> = None;
    let mut bundled_fakenvapi_ini: Option<PathBuf> = None;
    let mut extra_files: Vec<(PathBuf, PathBuf)> = Vec::new();

    for (rel, full) in opti_files {
        let file_name = rel.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if rel.components().count() == 1 && file_name.eq_ignore_ascii_case("optiscaler.dll") {
            optiscaler_dll = Some(full);
        } else if rel.components().count() == 1 && file_name.eq_ignore_ascii_case("optiscaler.ini")
        {
            optiscaler_ini = Some(full);
        } else if rel.components().count() == 1
            && (file_name.eq_ignore_ascii_case("nvapi64.dll")
                || file_name.eq_ignore_ascii_case("fakenvapi.dll"))
        {
            bundled_fakenvapi_dll = Some((file_name.to_ascii_lowercase(), full));
        } else if rel.components().count() == 1 && file_name.eq_ignore_ascii_case("fakenvapi.ini") {
            bundled_fakenvapi_ini = Some(full);
        } else if is_setup_script(&rel) {
            continue;
        } else {
            extra_files.push((rel, full));
        }
    }

    let dll_src =
        optiscaler_dll.context("The OptiScaler archive does not contain OptiScaler.dll")?;
    verify_x64_pe(&dll_src, "OptiScaler.dll")?;
    Ok(ExtractedArchiveLayout {
        dll_src,
        optiscaler_ini,
        bundled_fakenvapi_dll,
        bundled_fakenvapi_ini,
        extra_files,
    })
}

/// Extract `input.optiscaler_archive`, validate `OptiScaler.dll`, patch INIs,
/// and apply through `journal::apply_staged` / `journal::update_staged`.
/// Blocking.
pub(super) fn stage_and_apply_archive(
    input: StageArchiveInput,
    cancel: &CancellationToken,
) -> Result<Manifest> {
    let staging = StagingDir::new(&input.cache)?;
    let ExtractedArchiveLayout {
        dll_src,
        optiscaler_ini,
        bundled_fakenvapi_dll,
        bundled_fakenvapi_ini,
        extra_files,
    } = extract_archive_layout(&input.optiscaler_archive, staging.path(), cancel)?;

    let existing_ini_path = input.found.dir.join("OptiScaler.ini");
    let existing_ini_was_modified_or_untracked = existing_ini_path.is_file()
        && !is_tracked_unmodified_file(
            &existing_ini_path,
            Path::new("OptiScaler.ini"),
            input.previous_in_dir.as_ref(),
        );
    let template_ini = match optiscaler_ini {
        Some(path) => read_small_text(&path)?,
        None => String::new(),
    };
    let patched_template_ini = patch_optiscaler_ini_with_options(
        &template_ini,
        &input.config,
        PatchOptions {
            previous: None,
            default_shortcut_key: input.default_shortcut_key.as_deref(),
            keep_asi_plugins: true,
        },
    );

    let proxy_existing = if input.overwrite_proxy {
        Existing::Overwrite
    } else {
        Existing::Refuse
    };
    let mut staged = vec![
        StagedFile::from_file(input.config.proxy_dll.file_name(), dll_src, proxy_existing),
        StagedFile::from_bytes(
            "OptiScaler.ini",
            patched_template_ini.into_bytes(),
            Existing::Keep,
        ),
    ];

    let staged_has_optiscaler_dir = extra_files.iter().any(|(rel, _)| {
        rel.components()
            .next()
            .is_some_and(|c| c.as_os_str().eq_ignore_ascii_case("OptiScaler"))
    });
    for (rel, full) in extra_files {
        staged.push(StagedFile::from_file(rel, full, Existing::Keep));
    }

    let installed_nvapi64 = if let Some(fake_archive) = input.fakenvapi_archive {
        stage_fakenvapi_for_install(
            &fake_archive,
            staging.path(),
            bundled_fakenvapi_dll,
            bundled_fakenvapi_ini.as_deref(),
            &input.config,
            cancel,
            &mut staged,
        )?
    } else if input.stage_bundled_fakenvapi
        && input.config.gpu_driver == GpuDriverMode::MesaAuto
        && let Some((fake_name, fake_src)) = bundled_fakenvapi_dll
    {
        verify_x64_pe(&fake_src, &fake_name)?;
        let is_nvapi64 = fake_name.eq_ignore_ascii_case("nvapi64.dll");
        staged.push(StagedFile::from_file(fake_name, fake_src, Existing::Keep));
        if let Some(ini_path) = bundled_fakenvapi_ini {
            let raw = read_small_text(&ini_path)?;
            let patched = patch_fakenvapi_ini_for_config(&raw, None, &input.config);
            staged.push(StagedFile::from_bytes(
                "fakenvapi.ini",
                patched.into_bytes(),
                Existing::Keep,
            ));
        }
        is_nvapi64
    } else {
        false
    };

    if let Some(asi_src) = input.optipatcher_file {
        verify_x64_pe(&asi_src, "OptiPatcher.asi")?;
        staged.push(StagedFile::from_file(
            super::OPTIPATCHER_REL_PATH,
            asi_src,
            Existing::Keep,
        ));
    }

    let anr_ini_state = if let Some(anr_archive) = input.anr_fg_archive {
        stage_anr_fg_for_install(
            &anr_archive,
            AnrFgStageCtx {
                game_dir: &input.found.dir,
                existing_ini_path: &existing_ini_path,
                template_ini: &template_ini,
                staged_has_optiscaler_dir,
                previous_in_dir: input.previous_in_dir.as_ref(),
                config: &input.config,
                staging_root: staging.path(),
                cancel,
            },
            &mut staged,
        )?
    } else {
        None
    };

    let mut overrides = Vec::new();
    if let Some(stem) = input.config.proxy_dll.override_stem() {
        overrides.push(stem.to_string());
    }
    if installed_nvapi64 {
        overrides.push("nvapi64".to_string());
    }

    let patch_config = input.config.clone();
    let base = Manifest {
        kind: GraphicsMod::Optiscaler,
        version: input.version,
        exe: input.found.exe,
        machine: input.found.machine,
        api: input.found.api.unwrap_or(Api::Dxgi),
        dll: input.config.proxy_dll.file_name().to_string(),
        dir: input.found.dir.clone(),
        enabled: true,
        complete: false,
        overrides,
        files: Vec::new(),
        created_dirs: Vec::new(),
        addon: false,
        source: Some(input.source),
        optiscaler: Some(input.config),
        backups: Vec::new(),
    };

    let result_manifest = if let Some(prev) = &input.previous_in_dir {
        journal::update_staged(&input.journal_path, prev, base, staged, &|| {
            cancel.is_cancelled()
        })?
    } else {
        journal::apply_staged(&input.journal_path, base, staged, &|| cancel.is_cancelled())?
    };

    if existing_ini_was_modified_or_untracked && existing_ini_path.is_file() {
        let current_text = read_small_text(&existing_ini_path)?;
        let prev_cfg = input
            .previous_in_dir
            .as_ref()
            .and_then(|p| p.optiscaler.as_ref());
        let keep_asi_plugins = has_asi_plugins(&input.found.dir, &current_text);
        let surgically_patched = patch_optiscaler_ini_with_options(
            &current_text,
            &patch_config,
            PatchOptions {
                previous: prev_cfg,
                default_shortcut_key: input.default_shortcut_key.as_deref(),
                keep_asi_plugins,
            },
        );
        if surgically_patched != current_text {
            json_store::write_bytes(&existing_ini_path, surgically_patched.as_bytes())
                .with_context(|| format!("Could not save {}", existing_ini_path.display()))?;
        }
    }

    if let Some((ini_rel, true)) = anr_ini_state {
        patch_kept_anr_fg_ini(
            &input.found.dir.join(ini_rel),
            input
                .previous_in_dir
                .as_ref()
                .and_then(|p| p.optiscaler.as_ref()),
            &patch_config,
        )?;
    }

    Ok(result_manifest)
}

/// Validate a local `.7z` or `.zip` OptiScaler build archive and determine a
/// concise version string (`"<pe_ver> (local)"` or `"local-<short_sha>"`).
fn inspect_local_archive_version(
    archive: &Path,
    cache: &Path,
    cancel: &CancellationToken,
) -> Result<(String, String)> {
    let meta = std::fs::metadata(archive)
        .with_context(|| format!("Could not open {}", archive.display()))?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_LOCAL_ARCHIVE_BYTES {
        bail!(ReshadeError::InvalidOptiscalerArchive {
            reason: "The chosen file is empty, not a regular file, or exceeds 256 MiB".into(),
        });
    }
    let ext = archive
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if !matches!(ext.as_deref(), Some("7z" | "zip")) {
        bail!(ReshadeError::InvalidOptiscalerArchive {
            reason: "Choose a .7z or .zip OptiScaler build archive".into(),
        });
    }
    let title = archive
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "local-archive".to_string());
    let (sha, _) = sha256_file_with_size(archive)?;
    let short_sha = sha.get(..8).unwrap_or(&sha);

    let staging = StagingDir::new(cache)?;
    let probe_dir = staging.path().join("probe");
    extract_archive(archive, &probe_dir, cancel).map_err(|e| {
        if irori_runtime::is_cancelled(&e) {
            e
        } else {
            anyhow::Error::new(ReshadeError::InvalidOptiscalerArchive {
                reason: format!("{e:#}"),
            })
        }
    })?;
    let root = unwrap_single_root(&probe_dir);
    let files = collect_files(&root)?;
    let dll = files
        .into_iter()
        .find_map(|(rel, full)| {
            let name = rel.file_name()?.to_str()?;
            (rel.components().count() == 1 && name.eq_ignore_ascii_case("optiscaler.dll"))
                .then_some(full)
        })
        .ok_or_else(|| ReshadeError::InvalidOptiscalerArchive {
            reason: "Archive does not contain OptiScaler.dll".into(),
        })?;
    verify_x64_pe(&dll, "OptiScaler.dll").map_err(|e| ReshadeError::InvalidOptiscalerArchive {
        reason: format!("{e:#}"),
    })?;
    let version = match pe::read_file_version(&dll) {
        Some(v) => format!("{v} (local)"),
        None => format!("local-{short_sha}"),
    };
    Ok((title, version))
}

/// Install OptiScaler into a game folder from a user-chosen local `.7z` or
/// `.zip` archive with zero network requests.
pub async fn install_local_archive(
    req: LocalOptiscalerArchiveRequest,
    step: Arc<dyn Fn(Step) + Send + Sync>,
    cancel: CancellationToken,
) -> Result<Manifest> {
    step(Step::Checking);
    let found = {
        let root = req.game_root.clone();
        let configured = req.configured_exe.clone();
        let chosen = req.chosen_exe.clone();
        irori_core::task::spawn_blocking(move || {
            detect_target(&root, configured.as_deref(), chosen.as_deref())
        })
        .await??
    };

    if !found.dir.is_dir() {
        bail!(
            "The folder OptiScaler goes to, {}, does not exist",
            found.dir.display()
        );
    }

    let previous_in_dir = req
        .previous
        .filter(|prev| prev.complete && prev.dir == found.dir);

    let proxy_name = req.config.proxy_dll.file_name();
    let replaces_own_proxy = previous_in_dir
        .as_ref()
        .is_some_and(|prev| prev.dll.eq_ignore_ascii_case(proxy_name));
    if !replaces_own_proxy && !req.overwrite_proxy {
        let proxy_path = found.dir.join(proxy_name);
        let proxy_disabled = found
            .dir
            .join(format!("{proxy_name}{}", journal::DISABLED_SUFFIX));
        if tokio::fs::symlink_metadata(&proxy_path).await.is_ok()
            || tokio::fs::symlink_metadata(&proxy_disabled).await.is_ok()
        {
            bail!(ReshadeError::DllTaken {
                name: proxy_name.to_string(),
            });
        }
    }

    if cancel.is_cancelled() {
        bail!(irori_runtime::Cancelled);
    }

    step(Step::Writing);
    let cancel_bg = cancel.clone();
    irori_core::task::spawn_blocking(move || -> Result<Manifest> {
        let (title, version) =
            inspect_local_archive_version(&req.archive_path, &req.cache, &cancel_bg)?;
        stage_and_apply_archive(
            StageArchiveInput {
                optiscaler_archive: req.archive_path,
                found,
                version,
                source: ModSource {
                    id: "local".to_string(),
                    title,
                },
                config: req.config,
                previous_in_dir,
                overwrite_proxy: req.overwrite_proxy,
                default_shortcut_key: req.default_shortcut_key,
                journal_path: req.journal,
                cache: req.cache,
                fakenvapi_archive: None,
                optipatcher_file: None,
                anr_fg_archive: None,
                stage_bundled_fakenvapi: true,
            },
            &cancel_bg,
        )
    })
    .await
    .context("The local OptiScaler install stopped")?
}
