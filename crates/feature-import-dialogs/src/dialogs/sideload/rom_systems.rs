//! Emulated console system dropdown items and ROM/folder auto-detection.

use std::path::Path;
use std::sync::Arc;

use gpui_kit::SharedString;
use gpui_kit::component::select::{SearchableVec, SelectItem, SelectState};
use irori_engines::EngineManifest;
use irori_engines::manifest::Source;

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

/// Detect which emulated system a picked file or folder belongs to. Blocking; call off UI thread.
pub(super) fn detect_emulated_path(
    path: &Path,
    emulation: Option<&std::sync::Arc<dyn irori_ui::store_ports::emulation::EmulationPort>>,
) -> Option<&'static irori_engines::System> {
    if irori_ui::platform::fs_util::is_existing_dir(path)? {
        for sys in irori_engines::systems::all() {
            if sys
                .folder_main
                .iter()
                .chain(&sys.folder_title)
                .any(|rel| path.join(rel).is_file())
            {
                return Some(sys);
            }
        }
        return emulation
            .is_some_and(|e| e.has_dos_program(path))
            .then(|| irori_engines::systems::get("dos"))
            .flatten();
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    const NON_ROM: &[&str] = &[
        "exe", "com", "bat", "cmd", "ps1", "vbs", "sh", "appimage", "msi", "lnk", "desktop", "app",
    ];
    if NON_ROM.contains(&ext.as_str()) {
        return None;
    }
    irori_engines::systems::detect(path, None)
}

fn wildcard_matches_ci(pattern: &str, name: &str) -> bool {
    let (p, n) = (pattern.to_ascii_lowercase(), name.to_ascii_lowercase());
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
    manifest.sources.iter().any(|source| match source {
        Source::Windows { paths } => paths.iter().any(|p| {
            p.rsplit(['\\', '/'])
                .next()
                .is_some_and(|n| n.eq_ignore_ascii_case(file_name))
        }),
        Source::MacApp { bundle } => bundle.eq_ignore_ascii_case(file_name),
        Source::Path { names } => {
            let cand = match ext {
                Some("exe") => Some(stem),
                None => Some(file_name),
                _ => None,
            };
            cand.is_some_and(|c| names.iter().any(|n| n.eq_ignore_ascii_case(c)))
        }
        _ => false,
    })
}

/// Detect whether `path` looks like a known emulator executable (pure in-memory filename match).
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
    let mut fallback: Option<Arc<EngineManifest>> = None;
    for manifest in irori_engines::engines().iter() {
        if !manifest_matches_executable(manifest, file_name, stem, ext.as_deref()) {
            continue;
        }
        if preferred_system.is_some_and(|sys| manifest.systems.iter().any(|s| s == sys)) {
            return Some(manifest.clone());
        }
        fallback.get_or_insert_with(|| manifest.clone());
    }
    fallback
}
