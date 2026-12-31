//! [`GameInfo`] projection for [`crate::RomEntry`].

use std::path::{Path, PathBuf};

use irori_core::{GameInfo, HostPlatform, InstallPlatform, InstalledInfo, Runner};
use irori_engines::systems;

use crate::cover::{CoverSlot, cached_cover_slot, thumbnail_url};
use crate::{RomEntry, exo, romm};

/// What the library shows for an entry; `lb` is LaunchBox's matched Layer 1
/// art, and `probed` is disk-cached Libretro media (when previously probed).
pub(crate) fn game_info(
    e: &RomEntry,
    lb: crate::launchbox::LaunchBoxArt,
    probed: Option<&irori_extras::libretro_thumbs::probe::ProbedMedia>,
) -> GameInfo {
    let native = HostPlatform::current().native();
    let exo = e.exo.as_ref();
    let romm = e.romm.as_ref();
    let install_dir = if let Some(exo) = exo {
        exo.game_dir.clone()
    } else if let Some(r) = romm {
        if !r.installed {
            PathBuf::new()
        } else if let Some(dir) = &r.owned_dir {
            dir.clone()
        } else {
            e.path.parent().map(Path::to_path_buf).unwrap_or_default()
        }
    } else if e.system == "scummvm" {
        e.path.clone()
    } else {
        e.discs
            .first()
            .unwrap_or(&e.path)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    };
    let system = systems::get(&e.system);
    let local_cover = exo
        .and_then(|x| x.local_cover.as_deref())
        .map(exo::media::path_to_file_url)
        .or_else(|| romm.and_then(romm::local_cover_url));
    let is_installed = match romm {
        Some(r) => r.installed,
        None => exo.is_none_or(|x| x.installed),
    };
    let installable = romm.is_some() || exo.is_some_and(|x| x.archive_path.is_some());
    let probed_box = probed.and_then(|p| p.boxart_url.clone());
    let from_probed = local_cover.is_none() && lb.cover.is_none() && probed_box.is_some();
    let box_art = local_cover.or(lb.cover).or(probed_box).or_else(|| {
        system
            .filter(|s| !s.libretro.is_empty())
            .and_then(|s| thumbnail_url(&s.libretro, e.stem.trim()))
    });
    let probed_slot = from_probed
        .then(|| {
            probed
                .and_then(|p| p.boxart_size)
                .map(|(w, h)| crate::cover::cover_slot_for_dimensions(w, h))
        })
        .flatten();
    let slot = box_art
        .as_deref()
        .and_then(cached_cover_slot)
        .or(probed_slot)
        .unwrap_or(CoverSlot::Cover);
    let (art_cover, art_square, art_wide) = match slot {
        CoverSlot::Cover => (box_art, None, None),
        CoverSlot::Square => (None, box_art, None),
        CoverSlot::Wide => (None, None, box_art),
    };
    let art_logo = exo
        .and_then(|x| x.local_logo.as_deref())
        .map(exo::media::path_to_file_url)
        .or(lb.logo)
        .or_else(|| probed.and_then(|p| p.logo_url.clone()));
    let art_background = exo
        .and_then(|x| x.local_background.as_deref())
        .map(exo::media::path_to_file_url)
        .or(lb.fanart);
    GameInfo {
        runner: Some(Runner::Emulation),
        app_name: e.app_name.clone(),
        title: e.title.clone(),
        developer: exo
            .and_then(|x| x.developer.clone())
            .or_else(|| romm.and_then(|r| r.developer.clone())),
        publisher: exo.and_then(|x| x.publisher.clone()),
        description: exo
            .and_then(|x| x.notes.clone())
            .or_else(|| romm.and_then(|r| r.summary.clone())),
        genres: exo
            .map(|x| x.genres.clone())
            .or_else(|| romm.map(|r| r.genres.clone()))
            .unwrap_or_default(),
        release_date: exo
            .and_then(|x| x.release_date.clone())
            .or_else(|| romm.and_then(|r| r.release_date.clone())),
        art_cover,
        art_square,
        art_wide,
        art_logo,
        art_media: lb.media,
        art_background,
        is_installed,
        install: is_installed.then(|| InstalledInfo {
            install_path: install_dir.display().to_string(),
            executable: e.path.display().to_string(),
            install_size: String::new(),
            install_size_bytes: e.size,
            platform: native,
            scummvm_target: e.scummvm.as_ref().map(|m| m.target.clone()),
            ..Default::default()
        }),
        installable,
        cloud_save_enabled: romm.is_some(),
        can_run_offline: true,
        is_linux_native: native == InstallPlatform::Linux,
        is_mac_native: native == InstallPlatform::Mac,
        platforms: vec![native],
        system: Some(e.system.clone()),
        exo_collection: exo.map(|x| x.collection.id().to_string()),
        tags: e.tags.clone(),
        ..Default::default()
    }
    .finalize()
}
