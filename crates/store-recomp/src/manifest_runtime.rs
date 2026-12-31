//! Shared `recomplauncher.json` loading, effective [`BootSpec`] synthesis,
//! `.cue` to `.bin` disc resolution, and BYOD input-path resolution across
//! install, external import, repair, and launch.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use irori_recomp_api::{
    BootFiles, BootSpec, CatalogEntry, ExternalInputCopy, FileMode, Manifest, safe_rel_path,
};
use irori_settings_schema::AppSettings;

use crate::byod;
use crate::records::{ByodState, InstalledRecord, LinkKind};

/// Maximum bytes read from a `.cue` sheet when resolving its companion `.bin`.
const MAX_CUE_BYTES: u64 = 64 * 1024;

/// Read and parse `recomplauncher.json` inside `install_dir`, if present.
/// Logs a warning if the file exists but fails to parse or validate.
pub(crate) fn load_manifest(install_dir: &Path) -> Option<Manifest> {
    let path = install_dir.join("recomplauncher.json");
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            tracing::warn!("reading {}: {e}", path.display());
            return None;
        }
    };
    match irori_recomp_api::manifest::parse_manifest(&bytes) {
        Ok(m) => Some(m),
        Err(e) => {
            tracing::warn!("parsing {}: {e:#}", path.display());
            None
        }
    }
}

/// Merge catalog `boot` with hints inferred from bundled `recomplauncher.json`.
pub(crate) fn effective_boot(
    catalog_boot: Option<&BootSpec>,
    manifest: Option<&Manifest>,
) -> Option<BootSpec> {
    let mut boot = catalog_boot.cloned();
    let Some(m) = manifest else {
        return boot;
    };

    let inferred = m.inferred_boot_files();
    let explicit_template_inputs = !m.referenced_input_ids().is_empty();
    if let Some(inf) = inferred {
        let target = boot.get_or_insert_with(BootSpec::default);
        match &mut target.files {
            None => target.files = Some(inf),
            Some(existing) => {
                if existing.how == FileMode::Unknown
                    || (explicit_template_inputs && existing.how == FileMode::None)
                {
                    existing.how = inf.how;
                    if existing.flag.is_none() {
                        existing.flag = inf.flag;
                    }
                    if existing.env.is_none() {
                        existing.env = inf.env;
                    }
                    if existing.folder.is_none() {
                        existing.folder = inf.folder;
                    }
                }
                if existing
                    .accepts
                    .as_deref()
                    .map(str::trim)
                    .is_none_or(str::is_empty)
                {
                    existing.accepts = inf.accepts;
                }
                if existing
                    .what
                    .as_deref()
                    .map(str::trim)
                    .is_none_or(str::is_empty)
                {
                    existing.what = inf.what;
                }
            }
        }
    }

    if let Some(note) = m
        .player_note
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let target = boot.get_or_insert_with(BootSpec::default);
        if target
            .player_note
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty)
        {
            target.player_note = Some(note.to_owned());
        }
    }
    boot
}

/// Primary input id for `manifest` (defaults to `"game"`).
pub(crate) fn primary_input_id(manifest: Option<&Manifest>) -> String {
    manifest
        .and_then(Manifest::primary_input_id)
        .unwrap_or_else(|| "game".to_owned())
}

/// Whether the port passes its game file path on each launch (`flag`/`env` mode
/// or `{input:<id>}` templates in `recomplauncher.json`).
pub(crate) fn uses_flag_or_env(boot: Option<&BootSpec>, manifest: Option<&Manifest>) -> bool {
    let boot_flag_env = boot
        .and_then(|b| b.files.as_ref())
        .is_some_and(|f| matches!(f.how, FileMode::Flag | FileMode::Env));
    let manifest_flag_env = manifest.is_some_and(|m| {
        !m.referenced_input_ids().is_empty()
            || m.inputs.values().any(|i| {
                i.flag.as_deref().is_some_and(|s| !s.trim().is_empty())
                    || i.env.as_deref().is_some_and(|s| !s.trim().is_empty())
            })
    });
    boot_flag_env || manifest_flag_env
}

/// Resolve a `.cue` sheet path to its companion `.bin` disc image when
/// appropriate (unless `allowed_exts` explicitly requires `.cue` without `.bin`).
pub(crate) fn resolve_cue_to_bin(path: &Path, allowed_exts: &[String]) -> PathBuf {
    let is_cue = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cue"));
    if !is_cue || !path.is_file() {
        return path.to_path_buf();
    }
    let cue_only = !allowed_exts.is_empty()
        && allowed_exts.iter().any(|e| e.eq_ignore_ascii_case("cue"))
        && !allowed_exts.iter().any(|e| e.eq_ignore_ascii_case("bin"));
    if cue_only {
        return path.to_path_buf();
    }

    let Some(parent) = path.parent() else {
        return path.to_path_buf();
    };
    if let Some(from_sheet) = parse_cue_bin_target(path, parent) {
        return from_sheet;
    }
    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
        let candidate_name = format!("{stem}.bin");
        if let Some(found) = find_sibling_file(parent, Path::new(&candidate_name)) {
            return found;
        }
    }
    path.to_path_buf()
}

fn parse_cue_bin_target(cue_path: &Path, parent: &Path) -> Option<PathBuf> {
    let file = std::fs::File::open(cue_path).ok()?;
    let mut raw = Vec::new();
    file.take(MAX_CUE_BYTES).read_to_end(&mut raw).ok()?;
    let text = String::from_utf8_lossy(&raw);
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);

    let mut current_file: Option<PathBuf> = None;
    let mut first_bin: Option<PathBuf> = None;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = strip_ascii_keyword(trimmed, "FILE") {
            current_file = extract_cue_filename(rest)
                .and_then(|name| safe_rel_path(name).ok())
                .filter(|rel| !rel.as_os_str().is_empty())
                .filter(|rel| {
                    rel.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("bin"))
                })
                .and_then(|rel| find_sibling_file(parent, &rel));
            if first_bin.is_none()
                && let Some(found) = &current_file
            {
                first_bin = Some(found.clone());
            }
            continue;
        }
        if let Some(rest) = strip_ascii_keyword(trimmed, "TRACK")
            && let Some(found) = &current_file
        {
            let upper = rest.to_ascii_uppercase();
            if upper.contains("MODE1/") || upper.contains("MODE2/") {
                return Some(found.clone());
            }
        }
    }
    first_bin
}

fn strip_ascii_keyword<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
    let head = line.as_bytes().get(..keyword.len())?;
    if !head.eq_ignore_ascii_case(keyword.as_bytes()) {
        return None;
    }
    let rest = line.get(keyword.len()..)?;
    if rest.starts_with(char::is_whitespace) {
        Some(rest.trim_start())
    } else {
        None
    }
}

fn extract_cue_filename(rest: &str) -> Option<&str> {
    if let Some(after_quote) = rest.strip_prefix('"') {
        let end = after_quote.find('"')?;
        after_quote.get(..end).filter(|s| !s.trim().is_empty())
    } else {
        rest.split_whitespace().next().filter(|s| !s.is_empty())
    }
}

fn find_sibling_file(parent: &Path, rel: &Path) -> Option<PathBuf> {
    let exact = parent.join(rel);
    if exact.is_file() {
        return Some(exact);
    }
    // Single-segment case-insensitive fallback for Linux/case-sensitive FS.
    if rel.components().count() == 1
        && let Some(want) = rel.file_name().and_then(|n| n.to_str())
        && let Ok(rd) = std::fs::read_dir(parent)
    {
        for entry in rd.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().eq_ignore_ascii_case(want) {
                let cand = entry.path();
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    None
}

/// Resolve `(ByodState, input_paths)` for an externally installed recomp from
/// RecompLauncher `setup_inputs` or Quiver 4.x `copies` without modifying files
/// inside the external launcher's folder.
pub(crate) fn resolve_external_byod(
    install_dir: &Path,
    boot: Option<&BootSpec>,
    manifest: Option<&Manifest>,
    external_inputs: &BTreeMap<String, ExternalInputCopy>,
) -> (ByodState, BTreeMap<String, String>) {
    let mut input_paths = BTreeMap::new();
    for (id, copy) in external_inputs {
        if let Some(p) = copy.path.as_deref().filter(|p| p.exists()) {
            input_paths.insert(id.clone(), p.to_string_lossy().into_owned());
        } else if let Some(rel) = copy.placed_rel.as_deref() {
            let placed_full = install_dir.join(rel);
            if placed_full.exists() {
                input_paths.insert(id.clone(), placed_full.to_string_lossy().into_owned());
            }
        }
    }

    let primary_id = primary_input_id(manifest);
    let flag_or_env = uses_flag_or_env(boot, manifest);
    let primary_copy = external_inputs
        .get(&primary_id)
        .or_else(|| external_inputs.values().next());

    if let Some(copy) = primary_copy {
        if let Some(src) = copy.path.as_deref().filter(|p| p.exists()) {
            let src_str = src.to_string_lossy().into_owned();
            input_paths
                .entry(primary_id)
                .or_insert_with(|| src_str.clone());
            if flag_or_env {
                return (
                    ByodState::Linked {
                        source: src_str,
                        relative_target: None,
                        link_kind: LinkKind::FlagOrEnv,
                    },
                    input_paths,
                );
            }
            if copy.placed {
                return (
                    ByodState::Linked {
                        source: src_str,
                        relative_target: copy.placed_rel.clone(),
                        link_kind: LinkKind::ExternalPlaced,
                    },
                    input_paths,
                );
            }
            let folder_rel = existing_folder_target(install_dir, boot, src);
            let (relative_target, link_kind) = match folder_rel {
                Some(rel) => (Some(rel), LinkKind::ExternalPlaced),
                None => (None, LinkKind::FlagOrEnv),
            };
            return (
                ByodState::Linked {
                    source: src_str,
                    relative_target,
                    link_kind,
                },
                input_paths,
            );
        }

        if copy.placed && !flag_or_env {
            if let Some(rel) = copy.placed_rel.as_deref() {
                let full = install_dir.join(rel);
                if full.exists() {
                    let source = copy
                        .path
                        .as_deref()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_else(|| full.to_string_lossy().into_owned());
                    return (
                        ByodState::Linked {
                            source,
                            relative_target: Some(rel.to_owned()),
                            link_kind: LinkKind::ExternalPlaced,
                        },
                        input_paths,
                    );
                }
            }
            if let Some(orig) = copy.path.as_deref() {
                return (
                    ByodState::Linked {
                        source: orig.to_string_lossy().into_owned(),
                        relative_target: None,
                        link_kind: LinkKind::ExternalPlaced,
                    },
                    input_paths,
                );
            }
            return (ByodState::NotNeeded, input_paths);
        }

        if !copy.placed || flag_or_env {
            return (ByodState::Pending, input_paths);
        }
    }

    if flag_or_env && manifest.is_none_or(Manifest::has_required_inputs) {
        return (ByodState::Pending, input_paths);
    }

    (ByodState::NotNeeded, input_paths)
}

fn existing_folder_target(
    install_dir: &Path,
    boot: Option<&BootSpec>,
    src: &Path,
) -> Option<String> {
    let files: &BootFiles = boot.and_then(|b| b.files.as_ref())?;
    if files.how != FileMode::Folder {
        return None;
    }
    let rel_dir = safe_rel_path(files.folder.as_deref().unwrap_or(".")).ok()?;
    let fname = src.file_name()?;
    let dest = if rel_dir.as_os_str().is_empty() {
        install_dir.join(fname)
    } else {
        install_dir.join(&rel_dir).join(fname)
    };
    dest.exists().then(|| {
        dest.strip_prefix(install_dir)
            .unwrap_or(&dest)
            .to_string_lossy()
            .replace('\\', "/")
    })
}

/// Inputs for resolving BYOD state during a fresh Irori install or update.
pub(crate) struct InstallByodCtx<'a> {
    pub install_dir: &'a Path,
    pub entry: &'a CatalogEntry,
    pub title: &'a str,
    pub boot: Option<&'a BootSpec>,
    pub manifest: Option<&'a Manifest>,
    pub previous: Option<&'a InstalledRecord>,
    pub app_settings: &'a AppSettings,
    pub auto_discover: bool,
}

/// Resolve BYOD state and `input_paths` during a fresh Irori install or update.
pub(crate) fn resolve_install_byod(
    ctx: &InstallByodCtx<'_>,
) -> (ByodState, BTreeMap<String, String>) {
    let mut input_paths = ctx
        .previous
        .map(|p| p.input_paths.clone())
        .unwrap_or_default();
    let primary_id = primary_input_id(ctx.manifest);
    let file_mode = ctx
        .boot
        .and_then(|b| b.files.as_ref())
        .map(|f| f.how)
        .unwrap_or_else(|| ctx.entry.file_mode());

    let mut byod_state = match ctx.previous.map(|p| &p.byod) {
        Some(ByodState::Linked { source, .. }) if Path::new(source).exists() => {
            byod::link_byod(ctx.install_dir, ctx.boot, Path::new(source))
                .unwrap_or(ByodState::Pending)
        }
        _ => match file_mode {
            FileMode::None | FileMode::SelfManaged | FileMode::Unknown => ByodState::NotNeeded,
            FileMode::Folder | FileMode::Flag | FileMode::Env | FileMode::Setup => {
                let extra = if ctx.auto_discover {
                    crate::rom_index::discover_rom_roots()
                } else {
                    Vec::new()
                };
                let cands = byod::find_rom_candidates_with_extras(
                    ctx.app_settings,
                    &extra,
                    ctx.entry.origin.as_deref(),
                    ctx.title,
                );
                let exact: Vec<_> = cands.into_iter().filter(|c| c.exact_match).collect();
                if exact.len() == 1
                    && let Ok(linked) = byod::link_byod(ctx.install_dir, ctx.boot, &exact[0].path)
                {
                    linked
                } else {
                    ByodState::Pending
                }
            }
        },
    };

    if file_mode == FileMode::None && !uses_flag_or_env(ctx.boot, ctx.manifest) {
        byod_state = ByodState::NotNeeded;
    }

    if let ByodState::Linked { source, .. } = &byod_state {
        input_paths.insert(primary_id, source.clone());
    }
    (byod_state, input_paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_cue_to_data_bin_and_respects_cue_only_and_traversal_guard() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();

        // Multi-track Redump CUE: Track 01 is AUDIO, Track 02 is MODE2/2352 data.
        let cue = dir.join("Silent Hill (USA).cue");
        let audio = dir.join("Silent Hill (USA) (Track 1).bin");
        let data = dir.join("Silent Hill (USA) (Track 2).bin");
        std::fs::write(&audio, b"AUDIO").unwrap();
        std::fs::write(&data, b"DATA").unwrap();
        std::fs::write(
            &cue,
            "\u{FEFF}FILE \"Silent Hill (USA) (Track 1).bin\" BINARY\n  TRACK 01 AUDIO\nFILE \"Silent Hill (USA) (Track 2).bin\" BINARY\n  TRACK 02 MODE2/2352\n",
        )
        .unwrap();

        assert_eq!(resolve_cue_to_bin(&cue, &[]), data);
        assert_eq!(
            resolve_cue_to_bin(&cue, &["bin".into(), "cue".into()]),
            data
        );
        // Manifest asking exclusively for `.cue` keeps `.cue`.
        assert_eq!(resolve_cue_to_bin(&cue, &["cue".into()]), cue);

        // Unquoted FILE directive.
        let cue_unquoted = dir.join("simple.cue");
        let simple_bin = dir.join("simple_disc.bin");
        std::fs::write(&simple_bin, b"DISC").unwrap();
        std::fs::write(&cue_unquoted, "FILE simple_disc.bin BINARY\n").unwrap();
        assert_eq!(resolve_cue_to_bin(&cue_unquoted, &[]), simple_bin);

        // Fallback to `<stem>.bin` when CUE has traversal or no valid FILE line.
        let evil_cue = dir.join("fallback.cue");
        let fallback_bin = dir.join("fallback.bin");
        std::fs::write(&fallback_bin, b"FALLBACK").unwrap();
        std::fs::write(&evil_cue, "FILE \"../outside.bin\" BINARY\n").unwrap();
        assert_eq!(resolve_cue_to_bin(&evil_cue, &[]), fallback_bin);
    }

    #[test]
    fn resolve_external_byod_handles_placed_flag_and_missing_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let install = tmp.path().join("install");
        std::fs::create_dir_all(&install).unwrap();
        let rom = tmp.path().join("Silent Hill (USA).cue");
        std::fs::write(&rom, b"CUE").unwrap();

        let manifest = irori_recomp_api::manifest::parse_manifest(
            br#"{
                "inputs": [{ "id": "game", "formats": [{ "type": "file" }] }],
                "start": { "args": ["--game={input:game}"] }
            }"#,
        )
        .unwrap();
        let boot = effective_boot(None, Some(&manifest));

        let mut inputs = BTreeMap::new();
        inputs.insert(
            "game".into(),
            ExternalInputCopy {
                path: Some(rom.clone()),
                placed: false,
                placed_rel: None,
            },
        );
        let (state, map) = resolve_external_byod(&install, boot.as_ref(), Some(&manifest), &inputs);
        assert_eq!(
            state,
            ByodState::Linked {
                source: rom.to_string_lossy().into_owned(),
                relative_target: None,
                link_kind: LinkKind::FlagOrEnv,
            }
        );
        assert_eq!(map["game"], rom.to_string_lossy());

        // Missing path for flag/manifest input -> Pending.
        let (pending, _) =
            resolve_external_byod(&install, boot.as_ref(), Some(&manifest), &BTreeMap::new());
        assert_eq!(pending, ByodState::Pending);

        // Quiver `placed: true` without `placed_rel` uses ExternalPlaced so
        // unlink never deletes external files and moved source doesn't break launch.
        let mut q_inputs = BTreeMap::new();
        q_inputs.insert(
            "rom".into(),
            ExternalInputCopy {
                path: Some(tmp.path().join("deleted-download.z64")),
                placed: true,
                placed_rel: None,
            },
        );
        let (placed_state, _) = resolve_external_byod(&install, None, None, &q_inputs);
        assert!(matches!(
            placed_state,
            ByodState::Linked {
                relative_target: None,
                link_kind: LinkKind::ExternalPlaced,
                ..
            }
        ));
    }
}
