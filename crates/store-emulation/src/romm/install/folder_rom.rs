//! How RomM serves a ROM, and why Irori asks for its file list first.
//!
//! RomM's content endpoint (`GET /api/roms/{id}/content/{fs_name}`, the same
//! rule from RomM 4.0 to 5.5) sends the file itself when the ROM has exactly
//! one file, named in `Content-Disposition`, and a ZIP of every file (plus a
//! generated `.m3u`) when it has more, files in subfolders such as
//! `soundtrack/` included.
//!
//! The catalog cannot predict this: a ROM kept in a folder is named after the
//! folder (no extension), and `has_multiple_files` / `has_nested_single_file`
//! only count top-level files, so a folder with one game file and a
//! `soundtrack/` subfolder looks like a single file yet arrives as a ZIP.
//! Installs therefore read `GET /api/roms/{id}` and count its `files`. Some
//! servers answer that request with HTTP 502, so the download's own
//! `Content-Disposition` is the fallback.

use irori_romm_api::{Client, Rom, RomFile};
use irori_settings_schema::OpContext;

use super::is_zip_rom;
use crate::romm::RommMeta;

/// `GET /api/roms/{id}`, best effort: on failure the install falls back to
/// what the download turns out to be.
pub(super) async fn rom_detail(client: &Client, rom_id: u64, ctx: &OpContext) -> Option<Rom> {
    (ctx.step)("Fetching ROM file list from RomM");
    match client.rom_detail(rom_id).await {
        Ok(detail) => Some(detail),
        Err(err) => {
            tracing::warn!("reading the file list of RomM ROM {rom_id} failed: {err:#}");
            None
        }
    }
}

/// The real name of a ROM whose detail lists exactly one file.
pub(super) fn single_file_name(detail: &Rom) -> Option<String> {
    match detail.files.as_slice() {
        [file] if !file.file_name.trim().is_empty() => Some(file.file_name.clone()),
        _ => None,
    }
}

/// RomM file categories that no emulator reads: they stay on the server.
const EXTRA_CATEGORIES: [&str; 4] = ["screenshot", "soundtrack", "manual", "walkthrough"];

/// Leave out the files a game does not need to run. Updates, DLC, patches and
/// the like stay, and so does any file RomM did not classify. A ROM made of
/// extras only is kept whole.
pub(super) fn drop_extra_files(files: &mut Vec<RomFile>) {
    let is_extra = |file: &RomFile| EXTRA_CATEGORIES.contains(&file.category.as_str());
    if !files.iter().all(is_extra) {
        files.retain(|file| !is_extra(file));
    }
}

/// Whether RomM answered with a ZIP of the ROM's files although the ROM
/// itself is not a `.zip`.
pub(super) fn served_as_zip(served_name: Option<&str>, romm: &RommMeta) -> bool {
    served_name.is_some_and(|name| is_zip_rom("", name))
        && !is_zip_rom(&romm.fs_extension, &romm.fs_name)
}
