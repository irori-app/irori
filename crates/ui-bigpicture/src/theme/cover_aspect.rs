//! Original console cover aspect ratios for [`super::CoverShape::Auto`].
//!
//! Samples cached cover dimensions from `irori_ui::art::cached_aspect` (zero
//! synchronous disk I/O) and falls back to authentic hardware box-art ratios
//! when covers have not been cached yet.

use std::sync::Arc;

use irori_core::GameInfo;

use super::CoverShape;
use crate::layout::TILE_RATIO;

/// Minimum and maximum clamped aspect ratios (`height / width`) for
/// `CoverShape::Auto` so malformed art never collapses or blows out a shelf.
const MIN_AUTO_RATIO: f32 = 0.55;
const MAX_AUTO_RATIO: f32 = 1.65;
/// Maximum number of cached covers sampled per shelf/view for the median.
const MAX_ASPECT_SAMPLES: usize = 25;

/// Widest art drawn whole on a wide cover (`height / width`, 2.4:1). Wider
/// pictures are hero banners standing in for a cover, which carry no title.
const WIDEST_COVER: f32 = 1.0 / 2.4;
/// Share of a wide picture a cover may cut off before it is drawn whole over
/// a blurred copy instead. Steam's 616×353 capsules in 16:9 stay below it.
const CROP_ALLOWED: f32 = 0.03;

/// `height / width` of a wide cover sized to its art, `aspect`: 16:9 for art
/// that is not known yet, not wide, or a hero banner.
pub fn wide_cover_ratio(aspect: Option<f32>) -> f32 {
    let usual = CoverShape::Landscape.ratio();
    aspect
        .filter(|a| (WIDEST_COVER..usual).contains(a))
        .unwrap_or(usual)
}

/// Whether a wide picture of `aspect` loses too much of its sides, where the
/// title often is, when it fills a cover of `ratio` (both `height / width`).
pub fn wide_art_is_cut(aspect: Option<f32>, ratio: f32) -> bool {
    wide_cover_ratio(aspect) < ratio * (1.0 - CROP_ALLOWED)
}

/// Default authentic `height / width` box-art ratio for an emulated system id
/// when no cached cover dimensions exist yet.
pub fn system_default_cover_ratio(system_id: &str) -> f32 {
    match system_id {
        "snes" | "n64" | "lynx" | "virtualboy" | "atari2600" | "atari5200" | "atari7800" => 0.72,
        "gb" | "gbc" | "gba" | "psx" | "dreamcast" | "saturn" | "segacd" | "pce" | "pcecd"
        | "neogeocd" | "ngp" | "gamegear" | "3do" | "cdi" | "pcfx" | "pokemini" => 1.0,
        "nds" | "3ds" => 0.90,
        "switch" | "switch2" => 1.62,
        _ => TILE_RATIO,
    }
}

/// Detect whether `games` all belong to a single emulated system.
pub fn homogeneous_system(games: &[Arc<GameInfo>]) -> Option<&str> {
    let mut iter = games.iter().take(MAX_ASPECT_SAMPLES);
    let first = iter.next()?.system.as_deref()?;
    if first.is_empty() {
        return None;
    }
    iter.all(|g| g.system.as_deref() == Some(first))
        .then_some(first)
}

/// Compute the authentic `height / width` ratio for a shelf or system-filtered
/// grid when [`CoverShape::Auto`] is active.
///
/// For homogeneous single-system lists (or an explicitly named `system`),
/// computes the median cached cover aspect across up to 25 games (clamped to
/// `0.55..=1.65`) and falls back to [`system_default_cover_ratio`]. Mixed PC
/// or multi-system rows keep standard 2:3 portrait (`1.5`).
pub fn console_cover_ratio(
    games: &[Arc<GameInfo>],
    system: Option<&str>,
    lookup: impl Fn(&str) -> Option<f32>,
) -> f32 {
    let Some(sys) = system.or_else(|| homogeneous_system(games)) else {
        return TILE_RATIO;
    };
    let mut samples: Vec<f32> = games
        .iter()
        .take(MAX_ASPECT_SAMPLES)
        .filter_map(|g| g.cover_art().and_then(&lookup))
        .filter(|a| a.is_finite() && (0.4..=2.2).contains(a))
        .collect();
    if samples.is_empty() {
        return system_default_cover_ratio(sys);
    }
    samples.sort_by(f32::total_cmp);
    let mid = samples.len() / 2;
    let median = if samples.len() % 2 == 1 {
        samples[mid]
    } else {
        (samples[mid - 1] + samples[mid]) * 0.5
    };
    median.clamp(MIN_AUTO_RATIO, MAX_AUTO_RATIO)
}

/// Width and ratio for a shelf strip whose base tile width is `base_tile` and
/// baseline ratio is `1.5`, preserving visual area while ensuring the resulting
/// cover height never exceeds `base_tile * 1.5` (so uniform shelf heights stay
/// aligned during vertical scroll).
pub fn auto_strip_tile_size(base_tile: f32, ratio: f32, max_w: f32) -> (f32, f32) {
    let ratio = ratio.clamp(MIN_AUTO_RATIO, MAX_AUTO_RATIO);
    let base_h = base_tile * TILE_RATIO;
    let area_w = base_tile * (TILE_RATIO / ratio).sqrt();
    let max_h_w = base_h / ratio;
    let w = area_w.min(max_h_w).min(max_w.max(base_tile));
    (w, ratio)
}

impl CoverShape {
    pub const ALL: [CoverShape; 4] = [
        CoverShape::Auto,
        CoverShape::Portrait,
        CoverShape::Square,
        CoverShape::Landscape,
    ];

    pub fn id(self) -> &'static str {
        match self {
            CoverShape::Auto => "auto",
            CoverShape::Portrait => "portrait",
            CoverShape::Square => "square",
            CoverShape::Landscape => "landscape",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim() {
            "auto" => Some(Self::Auto),
            "portrait" => Some(Self::Portrait),
            "square" => Some(Self::Square),
            "landscape" => Some(Self::Landscape),
            _ => None,
        }
    }

    /// Height over width.
    pub fn ratio(self) -> f32 {
        match self {
            CoverShape::Auto | CoverShape::Portrait => 1.5,
            CoverShape::Square => 1.0,
            CoverShape::Landscape => 0.5625,
        }
    }

    /// The game's art that suits the shape best.
    pub fn art(self, game: &GameInfo) -> Option<&str> {
        match self {
            CoverShape::Auto | CoverShape::Portrait => game.cover_art(),
            CoverShape::Square => game
                .art_square
                .as_deref()
                .filter(|s| !s.is_empty())
                .or_else(|| game.cover_art()),
            CoverShape::Landscape => game.wide_cover_art(),
        }
    }
}

#[cfg(test)]
mod tests {
    use irori_core::Runner;

    use super::*;

    fn rom(app: &str, system: Option<&str>, cover: Option<&str>) -> Arc<GameInfo> {
        Arc::new(GameInfo {
            app_name: app.into(),
            title: app.into(),
            runner: Some(Runner::Emulation),
            system: system.map(str::to_owned),
            art_cover: cover.map(str::to_owned),
            ..Default::default()
        })
    }

    #[test]
    fn wide_covers_follow_the_shape_of_wide_art() {
        let usual = CoverShape::Landscape.ratio();
        for (w, h) in [(920.0, 430.0), (460.0, 215.0)] {
            assert_eq!(wide_cover_ratio(Some(h / w)), h / w);
            assert!(wide_art_is_cut(Some(h / w), usual));
            assert!(!wide_art_is_cut(Some(h / w), h / w));
        }
        // 16:9, Steam's capsule, a hero banner, box art and unknown art.
        for aspect in [
            Some(1080.0 / 1920.0),
            Some(353.0 / 616.0),
            Some(620.0 / 1920.0),
            Some(1.5),
            Some(f32::NAN),
            None,
        ] {
            assert_eq!(wide_cover_ratio(aspect), usual, "{aspect:?}");
            assert!(!wide_art_is_cut(aspect, usual), "{aspect:?}");
        }
    }

    #[test]
    fn defaults_and_median_cover_ratios_match_console_boxes() {
        let snes = vec![
            rom("smw", Some("snes"), Some("u1")),
            rom("alttp", Some("snes"), Some("u2")),
        ];
        assert!((console_cover_ratio(&snes, Some("snes"), |_| None) - 0.72).abs() < 1e-4);

        let psx = vec![rom("mgs", Some("psx"), Some("u1"))];
        assert!((console_cover_ratio(&psx, None, |_| None) - 1.0).abs() < 1e-4);

        let switch = vec![rom("botw", Some("switch"), Some("u1"))];
        assert!((console_cover_ratio(&switch, None, |_| None) - 1.62).abs() < 1e-4);

        let cached = vec![
            rom("a", Some("snes"), Some("a")),
            rom("b", Some("snes"), Some("b")),
            rom("c", Some("snes"), Some("c")),
        ];
        let ratio = console_cover_ratio(&cached, None, |u| match u {
            "a" => Some(0.68),
            "b" => Some(0.74),
            "c" => Some(0.71),
            _ => None,
        });
        assert!((ratio - 0.71).abs() < 1e-4);

        // Mixed systems keep standard 2:3 portrait.
        let mixed = vec![
            rom("smw", Some("snes"), Some("a")),
            rom("mgs", Some("psx"), Some("b")),
        ];
        assert!((console_cover_ratio(&mixed, None, |_| Some(0.70)) - 1.5).abs() < 1e-4);

        // Strip sizing preserves shelf height ceiling for vertical scroll alignment.
        let (w, r) = auto_strip_tile_size(10.0, 0.72, 20.0);
        assert!(w > 10.0);
        assert!(w * r <= 15.01);
        let (w_sw, r_sw) = auto_strip_tile_size(10.0, 1.62, 20.0);
        assert!(w_sw * r_sw <= 15.01);
    }
}
