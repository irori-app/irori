//! Apex Neural Rendering Frame Generation (ANR FG) and OptiScaler companion
//! staging, sectionless `nr_fg.ini` patching, custom provider path resolution,
//! and in-place reconfiguration helpers.

use super::ini::{parse_section_header, replace_ini_value};
use super::*;

/// Surgically patch top-level key/value pairs in a sectionless INI file such as
/// ANR FG's `nr_fg.ini`, preserving comments, spacing around `=`, line endings,
/// and all unmanaged keys (`path`, `nits_per_unit`, `build`, `model_size`, etc.).
pub fn patch_flat_ini(input: &str, updates: &[(&str, &str)]) -> String {
    if updates.is_empty() {
        return input.to_string();
    }

    let (has_bom, body) = match input.strip_prefix('\u{feff}') {
        Some(rest) => (true, rest),
        None => (false, input),
    };
    let eol = if body.contains("\r\n") { "\r\n" } else { "\n" };

    let mut applied = vec![false; updates.len()];
    let mut out_lines: Vec<String> = Vec::new();
    let mut in_section = false;

    for raw_line in body.split_inclusive('\n') {
        let (line_no_eol, line_eol) = if let Some(s) = raw_line.strip_suffix("\r\n") {
            (s, "\r\n")
        } else if let Some(s) = raw_line.strip_suffix('\n') {
            (s, "\n")
        } else {
            (raw_line, "")
        };

        let trimmed = line_no_eol.trim_start();
        if trimmed.starts_with(';') || trimmed.starts_with('#') || trimmed.is_empty() {
            out_lines.push(raw_line.to_string());
            continue;
        }
        if parse_section_header(trimmed).is_some() {
            in_section = true;
            out_lines.push(raw_line.to_string());
            continue;
        }
        if !in_section && let Some((lhs, rhs)) = line_no_eol.split_once('=') {
            let key_trimmed = lhs.trim();
            if let Some((idx, &(_, new_val))) = updates
                .iter()
                .enumerate()
                .find(|(_, (k, _))| k.eq_ignore_ascii_case(key_trimmed))
            {
                let patched = replace_ini_value(lhs, rhs, new_val);
                applied[idx] = true;
                out_lines.push(format!("{patched}{line_eol}"));
                continue;
            }
        }
        out_lines.push(raw_line.to_string());
    }

    for (idx, &(key, val)) in updates.iter().enumerate() {
        if !applied[idx] {
            if let Some(last) = out_lines.last_mut()
                && !last.ends_with('\n')
            {
                last.push_str(eol);
            }
            out_lines.push(format!("{key} = {val}{eol}"));
        }
    }

    let mut result = String::with_capacity(input.len() + 32);
    if has_bom {
        result.push('\u{feff}');
    }
    for line in out_lines {
        result.push_str(&line);
    }
    result
}

/// Surgically patch ANR FG's sectionless `nr_fg.ini` from `config`. Leaves the
/// file untouched when managed keys (`max_generated`, `scene_cut`) remain at
/// package defaults on fresh installs or unchanged from `previous`.
pub fn patch_anr_fg_ini(
    input: &str,
    previous: Option<&OptiscalerConfig>,
    config: &OptiscalerConfig,
) -> String {
    let should_write = |changed_from_prev: bool, non_default_for_fresh: bool| match previous {
        Some(_) => changed_from_prev,
        None => non_default_for_fresh,
    };

    let mut updates: Vec<(&str, &str)> = Vec::with_capacity(2);
    let max_gen = if config.anr_fg_max_generated == 0 {
        5
    } else {
        config.anr_fg_max_generated.clamp(1, 5)
    };
    let max_gen_str = match max_gen {
        1 => "1",
        2 => "2",
        3 => "3",
        4 => "4",
        _ => "5",
    };
    if should_write(
        previous.is_some_and(|p| p.anr_fg_max_generated != config.anr_fg_max_generated),
        config.anr_fg_max_generated != 0 && max_gen != 5,
    ) {
        updates.push(("max_generated", max_gen_str));
    }

    let scene_cut_on = config.anr_fg_scene_cut.unwrap_or(true);
    if should_write(
        previous.is_some_and(|p| p.anr_fg_scene_cut != config.anr_fg_scene_cut),
        !scene_cut_on,
    ) {
        updates.push(("scene_cut", if scene_cut_on { "1" } else { "0" }));
    }

    patch_flat_ini(input, &updates)
}

/// Resolve OptiScaler's relative `custom` providers folder matching upstream
/// `OptiScaler/dllmain.cpp`:
/// 1. `[Libraries] OptiDllPath` in `ini_text` when non-empty, not `auto`, and
///    a safe relative path inside `game_dir`.
/// 2. `OptiScaler/custom` when `OptiScaler/` is already present or staged.
/// 3. `custom` beside OptiScaler's proxy DLL otherwise (never creating a brand
///    new `OptiScaler/` folder that would shift `MainDllPath` away from
///    `game_dir`).
pub fn resolve_custom_providers_rel(
    game_dir: &Path,
    ini_text: &str,
    staged_has_optiscaler_dir: bool,
) -> PathBuf {
    if let Some(raw) = read_ini_value(ini_text, "Libraries", "OptiDllPath")
        && !raw.eq_ignore_ascii_case("auto")
    {
        let normalized = raw.replace('\\', "/");
        if let Some(safe) = relative_entry_path(Path::new(&normalized)) {
            return safe.join("custom");
        }
    }
    if staged_has_optiscaler_dir || game_dir.join("OptiScaler").is_dir() {
        PathBuf::from("OptiScaler").join("custom")
    } else {
        PathBuf::from("custom")
    }
}

/// Relative path of ANR FG's `nr_fg.ini` inside `manifest.dir`, if ANR FG is
/// installed for this manifest.
pub fn anr_fg_ini_rel_path(manifest: &Manifest) -> Option<PathBuf> {
    if let Some(rec) = manifest.files.iter().find(|r| {
        r.path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("nr_fg.ini"))
            && r.path
                .components()
                .any(|c| c.as_os_str().eq_ignore_ascii_case(ANR_FG_PROVIDER_NAME))
    }) {
        return Some(rec.path.clone());
    }
    if !manifest
        .optiscaler
        .as_ref()
        .is_some_and(|cfg| cfg.enable_anr_fg)
    {
        return None;
    }
    let ini_text = read_small_text(&manifest.dir.join("OptiScaler.ini")).unwrap_or_default();
    let candidate = resolve_custom_providers_rel(&manifest.dir, &ini_text, false)
        .join(ANR_FG_PROVIDER_NAME)
        .join(ANR_FG_INI_REL);
    manifest.dir.join(&candidate).is_file().then_some(candidate)
}

pub(super) struct ExtractedAnrFg {
    /// `(relative_path_inside_provider_dir, full_staged_path, is_nr_fg_ini)`
    pub(super) files: Vec<(PathBuf, PathBuf, bool)>,
}

pub(super) fn extract_anr_fg_addon(
    archive: &Path,
    stage_dir: &Path,
    cancel: &CancellationToken,
) -> Result<ExtractedAnrFg> {
    extract_archive(archive, stage_dir, cancel)?;
    let all_files = collect_files(stage_dir)?;
    let mut files = Vec::new();
    let mut dll_path: Option<PathBuf> = None;

    for (rel, full) in all_files {
        let mut comps = rel.components();
        let Some(first) = comps.next() else {
            continue;
        };
        if !first.as_os_str().eq_ignore_ascii_case(ANR_FG_PROVIDER_NAME) {
            continue;
        }
        let inner: PathBuf = comps.collect();
        if inner.as_os_str().is_empty() || is_setup_script(&inner) {
            continue;
        }
        let inner_norm = inner.to_string_lossy().replace('\\', "/");
        if inner_norm.eq_ignore_ascii_case(ANR_FG_DLL_REL) {
            dll_path = Some(full.clone());
        }
        let is_ini = inner_norm.eq_ignore_ascii_case(ANR_FG_INI_REL);
        files.push((inner, full, is_ini));
    }

    let dll_src = dll_path.context(
        "The ANR FG archive does not contain Apex Neural Rendering FG/dlssg/nvngx_dlssg.dll",
    )?;
    verify_x64_pe(&dll_src, "ANR FG nvngx_dlssg.dll")?;

    Ok(ExtractedAnrFg { files })
}

pub(super) fn is_anr_fg_provider_path(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case(ANR_FG_PROVIDER_NAME))
}

pub(super) struct DownloadedCompanions {
    pub(super) fakenvapi_rel: Option<OptiscalerRelease>,
    pub(super) fakenvapi_archive: Option<PathBuf>,
    pub(super) optipatcher_rel: Option<OptiscalerRelease>,
    pub(super) optipatcher_file: Option<PathBuf>,
    pub(super) anr_fg_rel: Option<OptiscalerRelease>,
    pub(super) anr_fg_archive: Option<PathBuf>,
}

pub(super) async fn download_install_companions(
    config: &OptiscalerConfig,
    endpoints: &OptiscalerEndpoints,
    cache: &Path,
    step: &Arc<dyn Fn(Step) + Send + Sync>,
    progress: &ProgressSink,
    cancel: &CancellationToken,
) -> Result<DownloadedCompanions> {
    let (fakenvapi_rel, fakenvapi_archive) = match config.gpu_driver {
        GpuDriverMode::MesaAuto => {
            step(Step::DownloadingFakenvapi);
            let rel = fetch_fakenvapi_release(endpoints, cache, false).await?;
            let archive = download_verified_asset(&rel, cache, progress, cancel).await?;
            (Some(rel), Some(archive))
        }
        GpuDriverMode::Nvidia => (None, None),
    };

    let (optipatcher_rel, optipatcher_file) = if config.enable_optipatcher {
        step(Step::DownloadingOptipatcher);
        let rel = fetch_optipatcher_release(endpoints, cache, false).await?;
        let file = download_verified_asset(&rel, cache, progress, cancel).await?;
        (Some(rel), Some(file))
    } else {
        (None, None)
    };

    let (anr_fg_rel, anr_fg_archive) = if config.enable_anr_fg {
        step(Step::DownloadingAnrFg);
        let rel = fetch_anr_fg_release(endpoints, cache, false).await?;
        let archive = download_verified_asset(&rel, cache, progress, cancel).await?;
        (Some(rel), Some(archive))
    } else {
        (None, None)
    };

    Ok(DownloadedCompanions {
        fakenvapi_rel,
        fakenvapi_archive,
        optipatcher_rel,
        optipatcher_file,
        anr_fg_rel,
        anr_fg_archive,
    })
}

pub(super) fn stage_fakenvapi_for_install(
    fake_archive: &Path,
    staging_root: &Path,
    bundled_dll: Option<(String, PathBuf)>,
    bundled_ini: Option<&Path>,
    config: &OptiscalerConfig,
    cancel: &CancellationToken,
    staged: &mut Vec<StagedFile>,
) -> Result<bool> {
    let fake_stage = staging_root.join("fakenvapi");
    extract_archive(fake_archive, &fake_stage, cancel)?;
    let fake_files = collect_files(&fake_stage)?;

    let picked = fake_files
        .iter()
        .find_map(|(rel, full)| {
            let name = rel.file_name()?.to_str()?;
            if name.eq_ignore_ascii_case("fakenvapi.dll")
                || name.eq_ignore_ascii_case("nvapi64.dll")
            {
                Some((name.to_ascii_lowercase(), full.clone()))
            } else {
                None
            }
        })
        .or(bundled_dll);
    let (fake_name, fake_src) =
        picked.context("The FakeNVAPI archive does not contain fakenvapi.dll or nvapi64.dll")?;
    verify_x64_pe(&fake_src, &fake_name)?;
    let installed_nvapi64 = fake_name.eq_ignore_ascii_case("nvapi64.dll");
    staged.push(StagedFile::from_file(fake_name, fake_src, Existing::Keep));

    let fake_ini_raw = fake_files
        .iter()
        .find(|(rel, _)| {
            rel.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("fakenvapi.ini"))
        })
        .map(|(_, full)| read_small_text(full))
        .or_else(|| bundled_ini.map(read_small_text))
        .transpose()?
        .unwrap_or_else(|| "[fakenvapi]\r\n".to_string());
    let patched_fake_ini = patch_fakenvapi_ini_for_config(&fake_ini_raw, None, config);
    staged.push(StagedFile::from_bytes(
        "fakenvapi.ini",
        patched_fake_ini.into_bytes(),
        Existing::Keep,
    ));
    Ok(installed_nvapi64)
}

pub(super) struct AnrFgStageCtx<'a> {
    pub(super) game_dir: &'a Path,
    pub(super) existing_ini_path: &'a Path,
    pub(super) template_ini: &'a str,
    pub(super) staged_has_optiscaler_dir: bool,
    pub(super) previous_in_dir: Option<&'a Manifest>,
    pub(super) config: &'a OptiscalerConfig,
    pub(super) staging_root: &'a Path,
    pub(super) cancel: &'a CancellationToken,
}

pub(super) fn stage_anr_fg_for_install(
    anr_archive: &Path,
    ctx: AnrFgStageCtx<'_>,
    staged: &mut Vec<StagedFile>,
) -> Result<Option<(PathBuf, bool)>> {
    let ini_for_path = if ctx.existing_ini_path.is_file() {
        read_small_text(ctx.existing_ini_path).unwrap_or_else(|_| ctx.template_ini.to_string())
    } else {
        ctx.template_ini.to_string()
    };
    let provider_rel =
        resolve_custom_providers_rel(ctx.game_dir, &ini_for_path, ctx.staged_has_optiscaler_dir)
            .join(ANR_FG_PROVIDER_NAME);
    let anr_stage = ctx.staging_root.join("anr_fg");
    let extracted = extract_anr_fg_addon(anr_archive, &anr_stage, ctx.cancel)?;

    let mut ini_state: Option<(PathBuf, bool)> = None;
    for (inner_rel, full_src, is_ini) in extracted.files {
        let target_rel = provider_rel.join(inner_rel);
        if is_ini {
            let target_path = ctx.game_dir.join(&target_rel);
            let modified_or_untracked = target_path.is_file()
                && !is_tracked_unmodified_file(&target_path, &target_rel, ctx.previous_in_dir);
            let raw = read_small_text(&full_src)?;
            let patched = patch_anr_fg_ini(&raw, None, ctx.config);
            ini_state = Some((target_rel.clone(), modified_or_untracked));
            staged.push(StagedFile::from_bytes(
                target_rel,
                patched.into_bytes(),
                Existing::Keep,
            ));
        } else {
            staged.push(StagedFile::from_file(
                target_rel,
                full_src,
                Existing::Overwrite,
            ));
        }
    }
    Ok(ini_state)
}

pub(super) fn is_tracked_unmodified_file(
    target_path: &Path,
    target_rel: &Path,
    previous: Option<&Manifest>,
) -> bool {
    let Some(rec) = previous.and_then(|p| p.files.iter().find(|r| r.path == target_rel)) else {
        return false;
    };
    std::fs::symlink_metadata(target_path)
        .ok()
        .is_some_and(|m| m.is_file() && m.len() == rec.size)
        && journal::sha256_file_with_size(target_path).is_ok_and(|(h, _)| h == rec.sha256)
}

pub(super) fn patch_kept_anr_fg_ini(
    anr_ini_path: &Path,
    prev_cfg: Option<&OptiscalerConfig>,
    config: &OptiscalerConfig,
) -> Result<()> {
    if !anr_ini_path.is_file() {
        return Ok(());
    }
    let current_text = read_small_text(anr_ini_path)?;
    let patched = patch_anr_fg_ini(&current_text, prev_cfg, config);
    if patched != current_text {
        json_store::write_bytes(anr_ini_path, patched.as_bytes())
            .with_context(|| format!("Could not save {}", anr_ini_path.display()))?;
    }
    Ok(())
}

pub(super) fn reconfigure_anr_fg_companion(
    dir: &Path,
    cache: &Path,
    manifest: &mut Manifest,
    new_config: &OptiscalerConfig,
    anr_fg_archive: Option<&Path>,
    cancel: &CancellationToken,
) -> Result<()> {
    if !new_config.enable_anr_fg {
        let anr_paths: Vec<PathBuf> = manifest
            .files
            .iter()
            .filter(|r| is_anr_fg_provider_path(&r.path))
            .map(|r| r.path.clone())
            .collect();
        for rel in anr_paths {
            remove_unmodified_tracked(dir, manifest, &rel);
        }
        let mut kept_dirs = Vec::new();
        for d in manifest.created_dirs.iter().rev() {
            let still_used = manifest.files.iter().any(|r| r.path.starts_with(d));
            if still_used {
                kept_dirs.push(d.clone());
            } else if let Err(err) = std::fs::remove_dir(dir.join(d)) {
                tracing::debug!("keeping non-empty directory {}: {err}", d.display());
            }
        }
        kept_dirs.reverse();
        manifest.created_dirs = kept_dirs;
        return Ok(());
    }

    let Some(anr_archive) = anr_fg_archive else {
        return Ok(());
    };
    let ini_text = read_small_text(&dir.join("OptiScaler.ini")).unwrap_or_default();
    let provider_rel =
        resolve_custom_providers_rel(dir, &ini_text, false).join(ANR_FG_PROVIDER_NAME);
    let staging = StagingDir::new(cache)?;
    let anr_stage = staging.path().join("anr_fg");
    let extracted = extract_anr_fg_addon(anr_archive, &anr_stage, cancel)?;

    for (inner_rel, src_path, is_ini) in extracted.files {
        let rel = provider_rel.join(inner_rel);
        ensure_no_symlinks(dir, &rel)?;
        let target = dir.join(&rel);
        if let Some(parent) = rel.parent() {
            let mut acc = PathBuf::new();
            for part in parent.components() {
                acc.push(part);
                let full = dir.join(&acc);
                if std::fs::symlink_metadata(&full).is_err() {
                    std::fs::create_dir(&full)?;
                    if !manifest.created_dirs.contains(&acc) {
                        manifest.created_dirs.push(acc.clone());
                    }
                }
            }
        }

        if is_ini {
            if std::fs::symlink_metadata(&target).is_err() {
                let raw = read_small_text(&src_path)?;
                let patched = patch_anr_fg_ini(&raw, None, new_config);
                let bytes = patched.into_bytes();
                let sha256 = journal::sha256_bytes(&bytes);
                let size = bytes.len() as u64;
                json_store::write_bytes(&target, &bytes)?;
                manifest.files.retain(|r| r.path != rel);
                manifest.files.push(journal::FileRecord {
                    path: rel,
                    sha256,
                    size,
                });
            } else {
                patch_kept_anr_fg_ini(&target, None, new_config)?;
            }
        } else {
            let (sha256, size) = journal::sha256_file_with_size(&src_path)?;
            journal::copy_file_atomic_pub(&src_path, &target)?;
            manifest.files.retain(|r| r.path != rel);
            manifest.files.push(journal::FileRecord {
                path: rel,
                sha256,
                size,
            });
        }
    }
    Ok(())
}
