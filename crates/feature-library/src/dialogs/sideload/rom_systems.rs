//! Emulated console system dropdown items and ROM/folder auto-detection.

use std::path::Path;

use gpui_kit::SharedString;
use gpui_kit::component::select::{SearchableVec, SelectItem, SelectState};

/// One emulated console or computer in the searchable system dropdown.
#[derive(Debug, Clone)]
pub(super) struct RomSystemItem {
    pub(super) id: String,
    pub(super) title: SharedString,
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

pub(super) type RomSystemSelect = SelectState<SearchableVec<RomSystemItem>>;

pub(super) fn rom_system_items() -> SearchableVec<RomSystemItem> {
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
