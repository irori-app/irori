//! Inline Web images fallback for [`super::MetadataFetcher`] when structured
//! sources return no matches. Queries one slot at a time (`Cover`, `Banner`,
//! or `Shortcut icon`), appends the selected console system name when relevant,
//! and filters out tiny or badly proportioned thumbnails before presenting
//! results for explicit user selection.

use irori_extras::web_images::{self, WebImage, WebShape};

use super::super::steamgrid::{ArtKind, web_search_query};

/// Maximum filtered suggestions shown inline per slot.
pub(crate) const MAX_WEB_RESULTS: usize = 12;

/// Artwork slot selectable inside the inline Web images fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum WebSlot {
    #[default]
    Cover,
    Banner,
    Icon,
}

impl WebSlot {
    pub(crate) const ALL: [Self; 3] = [Self::Cover, Self::Banner, Self::Icon];

    pub(crate) fn index(self) -> usize {
        match self {
            Self::Cover => 0,
            Self::Banner => 1,
            Self::Icon => 2,
        }
    }

    pub(crate) fn art_slot_index(self) -> usize {
        match self {
            Self::Cover => 0,
            Self::Banner => 3,
            Self::Icon => 5,
        }
    }

    pub(crate) fn art_kind(self) -> ArtKind {
        match self {
            Self::Cover => ArtKind::Cover,
            Self::Banner => ArtKind::Background,
            Self::Icon => ArtKind::Icon,
        }
    }

    pub(crate) fn shape(self) -> Option<WebShape> {
        match self {
            Self::Cover => None,
            Self::Banner => Some(WebShape::Wide),
            Self::Icon => Some(WebShape::Square),
        }
    }

    pub(crate) fn transparent(self) -> bool {
        matches!(self, Self::Icon)
    }
}

/// Build the search query for a web image fallback slot, folding in `system_name`
/// (e.g. `"Game Boy"`) when it isn't already part of `title`.
pub(crate) fn build_web_query(title: &str, system_name: Option<&str>, slot: WebSlot) -> String {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let base = match system_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(sys)
            if !trimmed
                .to_ascii_lowercase()
                .contains(&sys.to_ascii_lowercase()) =>
        {
            format!("{trimmed} {sys}")
        }
        _ => trimmed.to_owned(),
    };
    web_search_query(&base, slot.art_kind())
}

/// Filter out tiny thumbnails and extreme aspect ratios, then rank candidates
/// whose dimensions match `slot` ahead of unknown or less ideal shapes.
pub(crate) fn filter_web_images(
    images: Vec<WebImage>,
    slot: WebSlot,
    limit: usize,
) -> Vec<WebImage> {
    if limit == 0 {
        return Vec::new();
    }
    let (min_w, min_h, min_ratio, max_ratio) = match slot {
        WebSlot::Cover => (150u32, 150u32, 0.35f32, 2.4f32),
        WebSlot::Banner => (320u32, 120u32, 1.0f32, 5.0f32),
        WebSlot::Icon => (64u32, 64u32, 0.5f32, 2.0f32),
    };

    let mut ranked: Vec<(u8, u64, usize, WebImage)> = Vec::new();
    for (ix, img) in images.into_iter().enumerate() {
        let (tier, area) = if img.width > 0 && img.height > 0 {
            if img.width < min_w || img.height < min_h {
                continue;
            }
            let ratio = img.width as f32 / img.height as f32;
            if ratio < min_ratio || ratio > max_ratio {
                continue;
            }
            let preferred = match slot {
                WebSlot::Cover => (0.55..=1.15).contains(&ratio),
                WebSlot::Banner => ratio >= 1.5,
                WebSlot::Icon => (0.8..=1.25).contains(&ratio),
            };
            let tier = if preferred { 0 } else { 1 };
            (tier, u64::from(img.width) * u64::from(img.height))
        } else {
            (2, 0)
        };
        ranked.push((tier, area, ix, img));
    }

    irori_core::util::sort_by(&mut ranked, |a, b| {
        a.0.cmp(&b.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    ranked.truncate(limit);
    ranked.into_iter().map(|(_, _, _, img)| img).collect()
}

/// Fetch and filter inline Web image suggestions for one slot.
pub(crate) async fn search_web_slot(
    title: &str,
    system_name: Option<&str>,
    slot: WebSlot,
) -> anyhow::Result<Vec<WebImage>> {
    let query = build_web_query(title, system_name, slot);
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let raw = web_images::search(&query, slot.transparent(), slot.shape()).await?;
    Ok(filter_web_images(raw, slot, MAX_WEB_RESULTS))
}
