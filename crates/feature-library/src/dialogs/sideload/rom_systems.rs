//! Emulated console system dropdown items and ROM/folder auto-detection.

use std::path::Path;
use std::sync::Arc;

use gpui_kit::SharedString;
use gpui_kit::component::select::{SearchableVec, SelectItem, SelectState};
use irori_engines::EngineManifest;
use irori_engines::manifest::Source;

/// One emulated console or computer in the searchable system dropdown.
#[derive(Debug, Clone)]
pub(crate) struct RomSystemItem {
    pub(crate) id: String,
    pub(crate) title: SharedString,
}

impl SelectItem for RomSystemItem {
    type Value = String;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &String {
        &self.id
    }
}

pub(crate) type RomSystemSelect = SelectState<SearchableVec<RomSystemItem>>;

pub(crate) fn rom_system_items() -> SearchableVec<RomSystemItem> {
    let mut items: Vec<RomSystemItem> = irori_engines::systems::all()
        .iter()
        .map(|s| RomSystemItem {
            id: s.id.clone(),
            title: SharedString::from(if s.short.eq_ignore_ascii_case(&s.name) {
                s.name.clone()
            } else {
                format!("{} ({})", s.name, s.short)
            }),
        })
        .collect();
    irori_core::util::sort_by_key(&mut items, |i| i.title.to_lowercase());
    SearchableVec::new(items)
}

/// Detect which emulated system a picked file or folder belongs to across every
/// system in the Emulators catalog (single/compound extensions, ISO9660 disc
/// markers, binary headers, and game folders such as PS3/PS4/PS5/DOS).
/// Blocking; call off the UI thread.
pub(super) fn detect_emulated_path(path: &Path) -> Option<&'static irori_engines::System> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.is_dir() {
        for sys in irori_engines::systems::all() {
            if !sys.folder_main.is_empty()
                && sys.folder_main.iter().any(|rel| path.join(rel).is_file())
            {
                return Some(sys);
            }
            if !sys.folder_title.is_empty()
                && sys.folder_title.iter().any(|rel| path.join(rel).is_file())
            {
                return Some(sys);
            }
        }
        if irori_emulation::dos_program(path).is_some() {
            return irori_engines::systems::get("dos");
        }
        return None;
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if matches!(
        ext.as_str(),
        "exe"
            | "com"
            | "bat"
            | "cmd"
            | "ps1"
            | "vbs"
            | "sh"
            | "appimage"
            | "msi"
            | "lnk"
            | "desktop"
            | "app"
    ) {
        return None;
    }
    irori_engines::systems::detect(path, None)
}

fn wildcard_matches_ci(pattern: &str, name: &str) -> bool {
    let p = pattern.to_ascii_lowercase();
    let n = name.to_ascii_lowercase();
    match p.split_once('*') {
        Some((pre, post)) => {
            n.len() >= pre.len() + post.len() && n.starts_with(pre) && n.ends_with(post)
        }
        None => p == n,
    }
}

fn manifest_matches_executable(
    manifest: &EngineManifest,
    file_name: &str,
    stem: &str,
    ext: Option<&str>,
) -> bool {
    if manifest.custom {
        return false;
    }
    if manifest
        .binaries
        .windows
        .iter()
        .chain(&manifest.binaries.linux)
        .chain(&manifest.binaries.macos)
        .any(|pat| wildcard_matches_ci(pat, file_name))
    {
        return true;
    }
    for source in &manifest.sources {
        match source {
            Source::Windows { paths }
                if paths.iter().any(|p| {
                    p.rsplit(['\\', '/'])
                        .next()
                        .is_some_and(|n| n.eq_ignore_ascii_case(file_name))
                }) =>
            {
                return true;
            }
            Source::MacApp { bundle } if bundle.eq_ignore_ascii_case(file_name) => {
                return true;
            }
            Source::Path { names } => {
                let candidate = match ext {
                    Some("exe") => Some(stem),
                    None => Some(file_name),
                    _ => None,
                };
                if let Some(cand) = candidate
                    && names.iter().any(|n| n.eq_ignore_ascii_case(cand))
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Detect whether `path` looks like a known emulator executable (`.exe`,
/// `.AppImage`, `.app`, or extensionless binary) rather than a ROM file.
/// Pure in-memory filename matching (safe to call during UI render).
pub(super) fn detect_emulator_executable(
    path: &Path,
    preferred_system: Option<&str>,
) -> Option<Arc<EngineManifest>> {
    let file_name = path
        .file_name()?
        .to_str()?
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()?
        .trim();
    if file_name.is_empty() {
        return None;
    }
    let name_path = Path::new(file_name);
    let ext = name_path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if !matches!(ext.as_deref(), None | Some("exe" | "appimage" | "app")) {
        return None;
    }
    let stem = name_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);
    let engines = irori_engines::engines();
    let mut fallback: Option<Arc<EngineManifest>> = None;
    for manifest in engines.iter() {
        if !manifest_matches_executable(manifest, file_name, stem, ext.as_deref()) {
            continue;
        }
        if preferred_system.is_some_and(|sys| manifest.systems.iter().any(|s| s == sys)) {
            return Some(manifest.clone());
        }
        if fallback.is_none() {
            fallback = Some(manifest.clone());
        }
    }
    fallback
}
