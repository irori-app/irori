//! Box art slot classification and thumbnail URL helpers for emulated ROMs.

use irori_core::Paths;

use crate::{launchbox, names};

/// `game` with its boxes and Clear Logos in the order a ROM with `tags` wants them.
pub(crate) fn ranked(game: &launchbox::LaunchBoxGame, tags: &[String]) -> launchbox::LaunchBoxGame {
    launchbox::LaunchBoxGame {
        boxes: irori_extras::launchbox::rank(&game.boxes, tags)
            .into_iter()
            .cloned()
            .collect(),
        logos: irori_extras::launchbox::rank_logos(&game.logos, tags)
            .into_iter()
            .cloned()
            .collect(),
        ..game.clone()
    }
}

/// Which art slot fits a ROM box's aspect ratio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverSlot {
    /// Tall portrait cover (`width / height < 0.85`).
    Cover,
    /// Square or near-square case (`0.85 <= width / height < 1.33`).
    Square,
    /// Landscape horizontal box (`width / height >= 1.33`, such as US SNES/N64).
    Wide,
}

/// Classify a box image's dimensions into a library art slot.
pub fn cover_slot_for_dimensions(width: u32, height: u32) -> CoverSlot {
    if height == 0 {
        return CoverSlot::Cover;
    }
    let ratio = width as f32 / height as f32;
    if ratio < 0.85 {
        CoverSlot::Cover
    } else if ratio < 1.33 {
        CoverSlot::Square
    } else {
        CoverSlot::Wide
    }
}

/// Read the cached original file's header (without network traffic) to
/// classify a ROM cover by its real dimensions.
pub(crate) fn cached_cover_slot(url: &str) -> Option<CoverSlot> {
    use std::io::Read as _;
    let path = Paths::get().art_original(url);
    let file = std::fs::File::open(path).ok()?;
    let mut head = Vec::new();
    file.take(irori_extras::image_size::HEADER_BYTES as u64)
        .read_to_end(&mut head)
        .ok()?;
    let (w, h) = irori_extras::image_size::from_header(&head)?;
    Some(cover_slot_for_dimensions(w, h))
}

/// The libretro-thumbnails box art of a No-Intro/Redump named file. Fetched
/// on demand by the art pipeline, like any cover; a miss shows the
/// generated cover.
pub(crate) fn thumbnail_url(system: &str, stem: &str) -> Option<String> {
    let mut url = url::Url::parse("https://thumbnails.libretro.com/").ok()?;
    url.path_segments_mut()
        .ok()?
        .push(system)
        .push("Named_Boxarts")
        .push(&format!("{}.png", names::thumbnail_name(stem)));
    Some(url.to_string())
}
