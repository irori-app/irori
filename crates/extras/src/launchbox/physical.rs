//! Physical media (cartridge and disc) artwork classification and regional ranking
//! for LaunchBox's games database.

use serde::{Deserialize, Serialize};

use super::{IMAGE_BASE, matching};

/// Maximum physical media URLs returned per game after regional ranking.
pub const MAX_RANKED_PHYSICAL: usize = 4;
/// Maximum physical media entries kept per `(kind, region)` per game.
const MAX_MEDIA_PER_KIND_REGION: usize = 2;
/// Maximum physical media entries kept per game overall.
const MAX_MEDIA_PER_GAME: usize = 12;

/// Whether a console primarily uses cartridges or optical/magnetic discs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalMedium {
    Cartridge,
    Disc,
}

/// LaunchBox `<GameImage><Type>` variants kept for physical media cutouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhysicalKind {
    CartFront,
    Cart3D,
    FanartCartFront,
    Disc,
    FanartDisc,
}

impl PhysicalKind {
    /// Parse a LaunchBox `<GameImage><Type>` string into a physical media kind.
    pub(crate) fn from_xml(image_type: &str) -> Option<Self> {
        match image_type {
            "Cart - Front" => Some(Self::CartFront),
            "Cart - 3D" => Some(Self::Cart3D),
            "Fanart - Cart - Front" => Some(Self::FanartCartFront),
            "Disc" => Some(Self::Disc),
            "Fanart - Disc" => Some(Self::FanartDisc),
            _ => None,
        }
    }

    fn preference_rank(self) -> u8 {
        match self {
            Self::CartFront => 0,
            Self::Cart3D => 1,
            Self::FanartCartFront => 2,
            Self::Disc => 0,
            Self::FanartDisc => 1,
        }
    }
}

/// One physical-media cutout image (cartridge or disc) of a game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhysicalArt {
    /// The image's file name on LaunchBox's image server.
    pub file: String,
    /// LaunchBox's region ("North America", "Japan"), when it gives one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Cartridge scan/render or disc scan.
    pub kind: PhysicalKind,
}

impl PhysicalArt {
    /// The full-size image's address on LaunchBox's image server.
    pub fn url(&self) -> String {
        format!("{IMAGE_BASE}{}", self.file)
    }
}

const CART_KINDS: &[PhysicalKind] = &[
    PhysicalKind::CartFront,
    PhysicalKind::Cart3D,
    PhysicalKind::FanartCartFront,
];
const DISC_KINDS: &[PhysicalKind] = &[PhysicalKind::Disc, PhysicalKind::FanartDisc];

/// Physical media kinds that match `lb_platform`'s real hardware medium.
/// Platforms without physical console cartridges or discs (PC, arcade, home
/// computers on cassettes/floppies) return an empty slice.
pub fn physical_kinds_for_platform(lb_platform: &str) -> &'static [PhysicalKind] {
    match lb_platform {
        // Cartridge consoles and handhelds
        "Nintendo Entertainment System"
        | "Super Nintendo Entertainment System"
        | "Nintendo 64"
        | "Nintendo Game Boy"
        | "Nintendo Game Boy Color"
        | "Nintendo Game Boy Advance"
        | "Nintendo DS"
        | "Nintendo 3DS"
        | "Nintendo Switch"
        | "Nintendo Switch 2"
        | "Nintendo Virtual Boy"
        | "Nintendo Pokemon Mini"
        | "Sega Master System"
        | "Sega Genesis"
        | "Sega Mega Drive"
        | "Sega Game Gear"
        | "Sega 32X"
        | "Sega SG-1000"
        | "NEC TurboGrafx-16"
        | "NEC PC Engine SuperGrafx"
        | "SNK Neo Geo AES"
        | "SNK Neo Geo MVS"
        | "SNK Neo Geo Pocket"
        | "SNK Neo Geo Pocket Color"
        | "WonderSwan"
        | "WonderSwan Color"
        | "Atari 2600"
        | "Atari 5200"
        | "Atari 7800"
        | "Atari XEGS"
        | "Atari Lynx"
        | "Atari Jaguar"
        | "ColecoVision"
        | "Mattel Intellivision"
        | "Magnavox Odyssey 2"
        | "Philips Videopac+"
        | "GCE Vectrex"
        | "Sony Playstation Vita"
        | "Amstrad GX4000"
        | "Microsoft MSX"
        | "Microsoft MSX2" => CART_KINDS,

        // Optical and magnetic disc consoles
        "Nintendo Famicom Disk System"
        | "Nintendo 64DD"
        | "Nintendo GameCube"
        | "Nintendo Wii"
        | "Nintendo Wii U"
        | "Sega CD"
        | "Sega Saturn"
        | "Sega Dreamcast"
        | "Sony Playstation"
        | "Sony Playstation 2"
        | "Sony Playstation 3"
        | "Sony Playstation 4"
        | "Sony Playstation 5"
        | "Sony PSP"
        | "Microsoft Xbox"
        | "Microsoft Xbox 360"
        | "NEC TurboGrafx-CD"
        | "NEC PC-FX"
        | "SNK Neo Geo CD"
        | "Neo-Geo CD"
        | "Atari Jaguar CD"
        | "3DO Interactive Multiplayer"
        | "Philips CD-i"
        | "Commodore Amiga CD32" => DISC_KINDS,

        _ => &[],
    }
}

/// Primary physical medium for an Irori system id (used for console-aware
/// UI labels like "Cartridge" vs "Disc" in Game Settings -> Artwork).
pub fn medium_for_system(system_id: &str) -> Option<PhysicalMedium> {
    match system_id {
        "nes" | "snes" | "n64" | "gb" | "gbc" | "gba" | "nds" | "3ds" | "switch" | "switch2"
        | "virtualboy" | "pokemini" | "sms" | "genesis" | "gamegear" | "32x" | "sg1000" | "pce"
        | "ngp" | "wonderswan" | "atari2600" | "atari5200" | "atari7800" | "lynx" | "jaguar"
        | "coleco" | "intellivision" | "odyssey2" | "vsmile" | "vectrex" | "psvita" | "msx" => {
            Some(PhysicalMedium::Cartridge)
        }
        "gamecube" | "wii" | "wiiu" | "segacd" | "saturn" | "dreamcast" | "psx" | "ps2" | "ps3"
        | "ps4" | "ps5" | "psp" | "xbox" | "xbox360" | "pcecd" | "pcfx" | "neogeocd" | "3do"
        | "cdi" => Some(PhysicalMedium::Disc),
        _ => None,
    }
}

/// Only PNG and WebP can carry alpha transparency for floating cutouts.
pub(crate) fn may_have_alpha(file: &str) -> bool {
    let Some((_, ext)) = file.rsplit_once('.') else {
        return false;
    };
    ext.eq_ignore_ascii_case("png") || ext.eq_ignore_ascii_case("webp")
}

/// Append `art` to a game's physical media list when it matches `platform`'s
/// real hardware medium and respects deduplication and per-bucket caps.
pub(crate) fn push_physical_image(
    platform: &str,
    media: &mut Vec<PhysicalArt>,
    art: PhysicalArt,
) -> bool {
    if !physical_kinds_for_platform(platform).contains(&art.kind)
        || media.len() >= MAX_MEDIA_PER_GAME
    {
        return false;
    }
    if media.iter().any(|m| m.file.eq_ignore_ascii_case(&art.file)) {
        return false;
    }
    let same_bucket = media
        .iter()
        .filter(|m| m.kind == art.kind && m.region == art.region)
        .count();
    if same_bucket >= MAX_MEDIA_PER_KIND_REGION {
        return false;
    }
    media.push(art);
    true
}

/// Rank `media` for a ROM with `tags`, preferring the ROM's own regions first
/// and `CartFront` ahead of `Cart3D`, returning up to [`MAX_RANKED_PHYSICAL`]
/// deduplicated `https://images.launchbox-app.com/...` URLs.
pub fn rank_physical(media: &[PhysicalArt], tags: &[String]) -> Vec<String> {
    if media.is_empty() {
        return Vec::new();
    }
    let wanted = matching::wanted_regions(tags);
    let mut ranked: Vec<(usize, u8, usize, &PhysicalArt)> = media
        .iter()
        .enumerate()
        .map(|(ix, art)| {
            let place = match art.region.as_deref() {
                Some(r) => match wanted.iter().position(|w| w.eq_ignore_ascii_case(r)) {
                    Some(p) => p,
                    None if r.eq_ignore_ascii_case("World") => wanted.len(),
                    None => wanted.len() + 1,
                },
                None => wanted.len(),
            };
            (place, art.kind.preference_rank(), ix, art)
        })
        .collect();
    irori_core::util::sort_by_key(&mut ranked, |(place, kind_rank, ix, _)| {
        (*place, *kind_rank, *ix)
    });
    let mut urls = Vec::with_capacity(MAX_RANKED_PHYSICAL);
    let mut seen_files: Vec<&str> = Vec::with_capacity(MAX_RANKED_PHYSICAL);
    for (_, _, _, art) in ranked {
        if seen_files.iter().any(|f| f.eq_ignore_ascii_case(&art.file)) {
            continue;
        }
        seen_files.push(&art.file);
        urls.push(art.url());
        if urls.len() >= MAX_RANKED_PHYSICAL {
            break;
        }
    }
    urls
}

#[cfg(test)]
mod tests {
    use super::*;

    fn art(file: &str, region: Option<&str>, kind: PhysicalKind) -> PhysicalArt {
        PhysicalArt {
            file: file.into(),
            region: region.map(str::to_string),
            kind,
        }
    }

    #[test]
    fn platform_medium_separates_cartridge_disc_and_computer() {
        assert_eq!(
            physical_kinds_for_platform("Super Nintendo Entertainment System"),
            &[
                PhysicalKind::CartFront,
                PhysicalKind::Cart3D,
                PhysicalKind::FanartCartFront
            ]
        );
        assert_eq!(
            physical_kinds_for_platform("Atari Jaguar"),
            &[
                PhysicalKind::CartFront,
                PhysicalKind::Cart3D,
                PhysicalKind::FanartCartFront
            ]
        );
        assert_eq!(
            physical_kinds_for_platform("Atari Jaguar CD"),
            &[PhysicalKind::Disc, PhysicalKind::FanartDisc]
        );
        assert_eq!(
            physical_kinds_for_platform("Sony Playstation 2"),
            &[PhysicalKind::Disc, PhysicalKind::FanartDisc]
        );
        assert_eq!(
            physical_kinds_for_platform("Nintendo Famicom Disk System"),
            &[PhysicalKind::Disc, PhysicalKind::FanartDisc]
        );
        assert!(physical_kinds_for_platform("Windows").is_empty());
        assert!(physical_kinds_for_platform("Arcade").is_empty());

        assert_eq!(medium_for_system("snes"), Some(PhysicalMedium::Cartridge));
        assert_eq!(medium_for_system("ps2"), Some(PhysicalMedium::Disc));
        assert_eq!(medium_for_system("arcade"), None);
    }

    #[test]
    fn alpha_extension_filter_accepts_only_png_and_webp() {
        assert!(may_have_alpha("cart-us.png"));
        assert!(may_have_alpha("DISC.WEBP"));
        assert!(!may_have_alpha("cart.jpg"));
        assert!(!may_have_alpha("cart.jpeg"));
        assert!(!may_have_alpha("noext"));
    }

    #[test]
    fn rank_physical_orders_by_region_then_kind_and_caps_at_four() {
        let items = vec![
            art("jp-front.png", Some("Japan"), PhysicalKind::CartFront),
            art("eu-3d.png", Some("Europe"), PhysicalKind::Cart3D),
            art("eu-front.png", Some("Europe"), PhysicalKind::CartFront),
            art("eu-front.png", Some("Europe"), PhysicalKind::CartFront),
            art("world.webp", Some("World"), PhysicalKind::CartFront),
            art("none.png", None, PhysicalKind::CartFront),
            art(
                "us-front.png",
                Some("North America"),
                PhysicalKind::CartFront,
            ),
        ];
        let tags = vec!["Europe".to_string(), "Rev 1".to_string()];
        let urls = rank_physical(&items, &tags);
        assert_eq!(
            urls,
            [
                "https://images.launchbox-app.com/eu-front.png",
                "https://images.launchbox-app.com/eu-3d.png",
                "https://images.launchbox-app.com/world.webp",
                "https://images.launchbox-app.com/none.png",
            ]
        );
    }
}
