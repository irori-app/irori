//! The marks of the stores, launchers and emulators Irori names, from the project’s brand assets
//! (`assets/brand/stores`, see its `NOTICE.md`). Each is drawn
//! whole, in one colour: the text colour where it stands, so it reads on
//! every theme the way an icon does. A brand without a mark there is named
//! in text instead.

use std::sync::OnceLock;

use gpui_kit::component::Icon;
use irori_core::Runner;

const STORE_LOGOS_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/assets/store_logos.zst"));

static STORE_SVGS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();

/// A brand Irori has a mark for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StoreLogo {
    Steam,
    EpicGames,
    Gog,
    Itch,
    GameJolt,
    PlayStation,
    BattleNet,
    Ea,
    Ubisoft,
    Rockstar,
    RetroArch,
    Dolphin,
    Lutris,
    Heroic,
    Bottles,
    Faugus,
    Playnite,
    Romm,
    Thunderstore,
    GameBanana,
    NexusMods,
    Scummvm,
    Nuuvem,
    GamersGate,
    GreenManGaming,
    Fanatical,
    HumbleBundle,
    IndieGala,
}

impl StoreLogo {
    /// Every mark, for tests.
    pub const ALL: [StoreLogo; 28] = [
        StoreLogo::Steam,
        StoreLogo::EpicGames,
        StoreLogo::Gog,
        StoreLogo::Itch,
        StoreLogo::GameJolt,
        StoreLogo::PlayStation,
        StoreLogo::BattleNet,
        StoreLogo::Ea,
        StoreLogo::Ubisoft,
        StoreLogo::Rockstar,
        StoreLogo::RetroArch,
        StoreLogo::Dolphin,
        StoreLogo::Lutris,
        StoreLogo::Heroic,
        StoreLogo::Bottles,
        StoreLogo::Faugus,
        StoreLogo::Playnite,
        StoreLogo::Romm,
        StoreLogo::Thunderstore,
        StoreLogo::GameBanana,
        StoreLogo::NexusMods,
        StoreLogo::Scummvm,
        StoreLogo::Nuuvem,
        StoreLogo::GamersGate,
        StoreLogo::GreenManGaming,
        StoreLogo::Fanatical,
        StoreLogo::HumbleBundle,
        StoreLogo::IndieGala,
    ];

    /// A store's mark. Amazon, ZOOM and Xbox have none in Simple Icons,
    /// and added games, ROMs and launchers aren't one brand.
    pub fn of_runner(runner: Runner) -> Option<Self> {
        Some(match runner {
            Runner::Steam => StoreLogo::Steam,
            Runner::Legendary => StoreLogo::EpicGames,
            Runner::Gog => StoreLogo::Gog,
            Runner::Itch => StoreLogo::Itch,
            Runner::GameJolt => StoreLogo::GameJolt,
            Runner::Psn => StoreLogo::PlayStation,
            Runner::Nile
            | Runner::Zoom
            | Runner::Xbox
            | Runner::Sideload
            | Runner::Emulation
            | Runner::Launchers
            | Runner::Recomp => return None,
        })
    }

    /// A third-party launcher's mark by its id (`irori_launchers_data::Launcher::id`).
    pub fn of_launcher(id: &str) -> Option<Self> {
        Some(match id {
            "battlenet" => StoreLogo::BattleNet,
            "ea" => StoreLogo::Ea,
            "ubisoft" => StoreLogo::Ubisoft,
            "rockstar" => StoreLogo::Rockstar,
            _ => return None,
        })
    }

    /// An external desktop launcher's mark by its id (`heroic`, `lutris`,
    /// `bottles`, `faugus`, `playnite`, `scummvm`).
    pub fn of_importer(id: &str) -> Option<Self> {
        Some(match id {
            "heroic" => StoreLogo::Heroic,
            "lutris" => StoreLogo::Lutris,
            "bottles" => StoreLogo::Bottles,
            "faugus" => StoreLogo::Faugus,
            "playnite" => StoreLogo::Playnite,
            "scummvm" => StoreLogo::Scummvm,
            _ => return None,
        })
    }

    /// An emulator's mark by its engine id (`assets/engines/<id>.json`).
    pub fn of_engine(id: &str) -> Option<Self> {
        Some(match id {
            "retroarch" => StoreLogo::RetroArch,
            "dolphin" => StoreLogo::Dolphin,
            "scummvm" => StoreLogo::Scummvm,
            _ => return None,
        })
    }

    /// Index matching `STORE_LOGO_FILES` in `crates/ui/build.rs`.
    fn index(self) -> usize {
        match self {
            StoreLogo::Steam => 0,
            StoreLogo::EpicGames => 1,
            StoreLogo::Gog => 2,
            StoreLogo::Itch => 3,
            StoreLogo::GameJolt => 4,
            StoreLogo::PlayStation => 5,
            StoreLogo::BattleNet => 6,
            StoreLogo::Ea => 7,
            StoreLogo::Ubisoft => 8,
            StoreLogo::Rockstar => 9,
            StoreLogo::RetroArch => 10,
            StoreLogo::Dolphin => 11,
            StoreLogo::Lutris => 12,
            StoreLogo::Heroic => 13,
            StoreLogo::Bottles => 14,
            StoreLogo::Faugus => 15,
            StoreLogo::Playnite => 16,
            StoreLogo::Romm => 17,
            StoreLogo::Thunderstore => 18,
            StoreLogo::GameBanana => 19,
            StoreLogo::NexusMods => 20,
            StoreLogo::Scummvm => 21,
            StoreLogo::Nuuvem => 22,
            StoreLogo::GamersGate => 23,
            StoreLogo::GreenManGaming => 24,
            StoreLogo::Fanatical => 25,
            StoreLogo::HumbleBundle => 26,
            StoreLogo::IndieGala => 27,
        }
    }

    /// The bundled monochrome SVG.
    pub fn svg(self) -> &'static [u8] {
        let svgs = STORE_SVGS
            .get_or_init(|| crate::theme::unpack_zstd_bundle(STORE_LOGOS_ZST).unwrap_or_default());
        svgs.get(self.index()).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The mark as an icon: sized like one and drawn in the text colour
    /// (or whatever `text_color` the caller sets).
    pub fn icon(self) -> Icon {
        Icon::empty().data(self.svg())
    }
}

/// `runner`'s mark as an icon, else `fallback`: what store cards and
/// buttons show beside a store's name.
pub fn runner_icon(runner: Runner, fallback: impl Into<Icon>) -> Icon {
    match StoreLogo::of_runner(runner) {
        Some(logo) => logo.icon(),
        None => fallback.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mark_is_a_plain_one_colour_svg() {
        for logo in StoreLogo::ALL {
            let svg = std::str::from_utf8(logo.svg()).expect("UTF-8");
            assert!(svg.starts_with("<svg "), "{logo:?}");
            assert!(svg.contains(r#"viewBox="0 0 24 24""#), "{logo:?}");
            // Drawn in the text colour: a mark that brought its own colours
            // or pictures couldn't be held legible on every theme.
            for colour in ["fill=", "stroke=", "<image", "style="] {
                assert!(!svg.contains(colour), "{logo:?} has {colour}");
            }
        }
    }

    #[test]
    fn stores_without_a_mark_keep_their_text() {
        assert_eq!(
            StoreLogo::of_runner(Runner::Legendary),
            Some(StoreLogo::EpicGames)
        );
        for runner in [Runner::Nile, Runner::Zoom, Runner::Xbox, Runner::Sideload] {
            assert_eq!(StoreLogo::of_runner(runner), None, "{runner:?}");
        }
        assert_eq!(
            StoreLogo::of_launcher("rockstar"),
            Some(StoreLogo::Rockstar)
        );
        assert_eq!(StoreLogo::of_launcher("xbox"), None);
        assert_eq!(
            StoreLogo::of_engine("retroarch"),
            Some(StoreLogo::RetroArch)
        );
        assert_eq!(StoreLogo::of_engine("scummvm"), Some(StoreLogo::Scummvm));
        assert_eq!(StoreLogo::of_importer("scummvm"), Some(StoreLogo::Scummvm));
        assert_eq!(StoreLogo::of_engine("duckstation"), None);
    }
}
