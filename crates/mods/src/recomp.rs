//! Native PC recompilation and decompilation mod support (N64Recomp `.nrm`,
//! libultraship / HarbourMasters `.otr` and `.o2r`, and HedgeModManager-style
//! `<ModFolder>/mod.ini` layouts).

use std::path::Path;

/// File extensions for standalone recompilation mod packages that must stay
/// intact instead of being unpacked as ZIP archives.
pub const PACKAGE_EXTENSIONS: &[&str] = &["nrm", "otr", "o2r"];

/// Marker file placed inside an N64Recomp game directory to keep saves,
/// configuration, and `mods/` portable alongside the executable.
pub const N64RECOMP_PORTABLE_MARKER: &str = "portable.txt";

/// How a native PC recompilation or decompilation port loads community mods.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RecompLoaderKind {
    /// N64Recomp `.nrm` standalone mod packages (loaded from `mods/`).
    Nrm,
    /// libultraship / HarbourMasters `.otr` and `.o2r` packages (loaded from `mods/`).
    OtrO2r,
    /// HedgeModManager-style mod folders (`mods/<ModFolder>/mod.ini`).
    ModFolder,
}

/// Static modding profile for a known PC recompilation or decompilation port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecompModProfile {
    /// Canonical recompilation catalog id (e.g. `"zelda64recomp"`, `"shipwright"`).
    pub id: &'static str,
    /// Catalog ids and title aliases matched (case- and punctuation-insensitively).
    pub aliases: &'static [&'static str],
    /// Filenames directly inside `game_dir` that uniquely identify this port.
    pub dir_markers: &'static [&'static str],
    /// How this port discovers and loads installed mods.
    pub loader: RecompLoaderKind,
    /// Relative directory inside the game folder where mods are loaded from.
    pub mods_dir: &'static str,
    /// Verified GameBanana game hub id, or `None` to fall back to `gamebanana::search_game`.
    pub gamebanana_game_id: Option<u64>,
    /// Preferred GameBanana search query when `gamebanana_game_id` is `None`.
    pub gamebanana_search_name: Option<&'static str>,
    /// Whether N64Recomp's `portable.txt` marker keeps `mods/` inside `game_dir`.
    pub supports_portable_marker: bool,
}

/// Known PC recompilation and decompilation modding profiles.
///
/// Only verified GameBanana game hub ids are populated directly; entries with
/// `gamebanana_game_id: None` rely on `gamebanana::search_game` fallback.
pub const PROFILES: &[RecompModProfile] = &[
    RecompModProfile {
        id: "zelda64recomp",
        aliases: &[
            "zelda64recomp",
            "zelda64recompiled",
            "majoras-mask-recomp",
            "majorasmaskrecomp",
            "majora's mask: recompiled",
            "majoras mask recompiled",
            "zelda 64: recompiled",
            "mm zelda 64: recompiled",
            "mm64rc",
        ],
        dir_markers: &[
            "Zelda64Recompiled",
            "Zelda64Recompiled.exe",
            "Zelda64Recompiled.AppImage",
        ],
        loader: RecompLoaderKind::Nrm,
        mods_dir: "mods",
        // Verified: https://gamebanana.com/games/21763 (MM Zelda 64: Recompiled)
        gamebanana_game_id: Some(21763),
        gamebanana_search_name: Some("Zelda 64: Recompiled"),
        supports_portable_marker: true,
    },
    RecompModProfile {
        id: "banjorecomp",
        aliases: &[
            "banjorecomp",
            "banjorecompiled",
            "banjo-recomp",
            "banjo-kazooie-recomp",
            "banjo: recompiled",
            "banjo recompiled",
            "banjo-kazooie: recompiled",
            "bkpc",
        ],
        dir_markers: &[
            "BanjoRecompiled",
            "BanjoRecompiled.exe",
            "BanjoRecompiled.AppImage",
        ],
        loader: RecompLoaderKind::Nrm,
        mods_dir: "mods",
        gamebanana_game_id: None,
        gamebanana_search_name: Some("Banjo: Recompiled"),
        supports_portable_marker: true,
    },
    RecompModProfile {
        id: "starfox64recomp",
        aliases: &[
            "starfox64recomp",
            "starfox64recompiled",
            "star-fox-64-recomp",
            "starfox 64: recompiled",
            "star fox 64: recompiled",
        ],
        dir_markers: &[
            "Starfox64Recompiled",
            "Starfox64Recompiled.exe",
            "Starfox64Recompiled.AppImage",
        ],
        loader: RecompLoaderKind::Nrm,
        mods_dir: "mods",
        gamebanana_game_id: None,
        gamebanana_search_name: Some("Star Fox 64: Recompiled"),
        supports_portable_marker: true,
    },
    RecompModProfile {
        id: "goemon64recomp",
        aliases: &[
            "goemon64recomp",
            "goemon64recompiled",
            "goemon-64-recomp",
            "goemon 64: recompiled",
            "mystical ninja starring goemon: recompiled",
        ],
        dir_markers: &[
            "Goemon64Recompiled",
            "Goemon64Recompiled.exe",
            "Goemon64Recompiled.AppImage",
        ],
        loader: RecompLoaderKind::Nrm,
        mods_dir: "mods",
        gamebanana_game_id: None,
        gamebanana_search_name: Some("Goemon 64: Recompiled"),
        supports_portable_marker: true,
    },
    RecompModProfile {
        id: "dinosaurplanetrecomp",
        aliases: &[
            "dinosaurplanetrecomp",
            "dinosaurplanetrecompiled",
            "dinosaur-planet-recomp",
            "dinosaur planet: recompiled",
        ],
        dir_markers: &[
            "DinosaurPlanetRecompiled",
            "DinosaurPlanetRecompiled.exe",
            "DinosaurPlanetRecompiled.AppImage",
        ],
        loader: RecompLoaderKind::Nrm,
        mods_dir: "mods",
        gamebanana_game_id: None,
        gamebanana_search_name: Some("Dinosaur Planet: Recompiled"),
        supports_portable_marker: true,
    },
    RecompModProfile {
        id: "mariokart64recomp",
        aliases: &[
            "mariokart64recomp",
            "mariokart64recompiled",
            "mario-kart-64-recomp",
            "mario kart 64: recompiled",
        ],
        dir_markers: &[
            "MarioKart64Recompiled",
            "MarioKart64Recompiled.exe",
            "MarioKart64Recompiled.AppImage",
        ],
        loader: RecompLoaderKind::Nrm,
        mods_dir: "mods",
        gamebanana_game_id: None,
        gamebanana_search_name: Some("Mario Kart 64: Recompiled"),
        supports_portable_marker: true,
    },
    RecompModProfile {
        id: "shipwright",
        aliases: &[
            "shipwright",
            "soh",
            "ship-of-harkinian",
            "ship of harkinian",
        ],
        dir_markers: &["soh.elf", "soh.exe", "soh.otr", "soh.o2r", "soh.AppImage"],
        loader: RecompLoaderKind::OtrO2r,
        mods_dir: "mods",
        // Verified: https://gamebanana.com/games/16121 (Ship of Harkinian)
        gamebanana_game_id: Some(16121),
        gamebanana_search_name: Some("Ship of Harkinian"),
        supports_portable_marker: false,
    },
    RecompModProfile {
        id: "2ship2harkinian",
        aliases: &[
            "2ship2harkinian",
            "2ship",
            "2s2h",
            "2-ship-2-harkinian",
            "2 ship 2 harkinian",
        ],
        dir_markers: &["2s2h.elf", "2s2h.exe", "2ship.o2r", "2s2h.AppImage"],
        loader: RecompLoaderKind::OtrO2r,
        mods_dir: "mods",
        // Verified: https://gamebanana.com/games/20371 (2Ship2Harkinian)
        gamebanana_game_id: Some(20371),
        gamebanana_search_name: Some("2Ship2Harkinian"),
        supports_portable_marker: false,
    },
    RecompModProfile {
        id: "spaghettikart",
        aliases: &["spaghettikart", "spaghetti-kart", "spaghetti kart"],
        dir_markers: &[
            "Spaghettify",
            "SpaghettiKart.exe",
            "spaghetti.o2r",
            "SpaghettiKart.AppImage",
        ],
        loader: RecompLoaderKind::OtrO2r,
        mods_dir: "mods",
        // Verified: https://gamebanana.com/games/22970 (SpaghettiKart)
        gamebanana_game_id: Some(22970),
        gamebanana_search_name: Some("SpaghettiKart"),
        supports_portable_marker: false,
    },
    RecompModProfile {
        id: "starship",
        aliases: &[
            "starship",
            "harbourmasters-starship",
            "starship-sf64",
            "starship star fox 64",
        ],
        dir_markers: &["starship.o2r", "Starship.exe", "Starship.AppImage"],
        loader: RecompLoaderKind::OtrO2r,
        mods_dir: "mods",
        gamebanana_game_id: None,
        gamebanana_search_name: Some("Starship"),
        supports_portable_marker: false,
    },
    RecompModProfile {
        id: "unleashedrecomp",
        aliases: &[
            "unleashedrecomp",
            "unleashed-recomp",
            "unleashedrecompiled",
            "unleashed recompiled",
            "sonic unleashed: recompiled",
            "sonic unleashed recompiled",
        ],
        dir_markers: &[
            "UnleashedRecomp",
            "UnleashedRecomp.exe",
            "UnleashedRecomp.AppImage",
        ],
        loader: RecompLoaderKind::ModFolder,
        mods_dir: "mods",
        // Verified: https://gamebanana.com/games/21975 (Unleashed Recompiled)
        gamebanana_game_id: Some(21975),
        gamebanana_search_name: Some("Unleashed Recompiled"),
        supports_portable_marker: false,
    },
];

/// Whether `name` is a standalone recompilation mod package filename
/// (`.nrm`, `.otr`, or `.o2r`, case-insensitive, non-empty stem).
pub fn is_standalone_package_name(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty()
        && PACKAGE_EXTENSIONS
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
}

/// Whether `path` points to a standalone recompilation mod package
/// (`.nrm`, `.otr`, or `.o2r`, case-insensitive).
pub fn is_standalone_package(path: &Path) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    is_standalone_package_name(&name.to_string_lossy())
}

/// Look up a static recompilation modding profile by catalog `app_name`,
/// display `title`, or marker files directly inside `game_dir`.
///
/// Pure and deterministic with zero network I/O.
pub fn lookup_profile(
    app_name: &str,
    title: &str,
    game_dir: Option<&Path>,
) -> Option<&'static RecompModProfile> {
    if let Some(profile) = match_key(app_name) {
        return Some(profile);
    }
    if let Some(profile) = match_key(title) {
        return Some(profile);
    }
    game_dir.and_then(match_game_dir)
}

/// Whether an N64Recomp installation in `game_dir` is running in portable mode
/// (a case-insensitive `portable.txt` file exists directly inside `game_dir`).
pub fn is_n64recomp_portable(game_dir: &Path) -> bool {
    let Ok(read) = std::fs::read_dir(game_dir) else {
        return false;
    };
    read.flatten().any(|entry| {
        entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(N64RECOMP_PORTABLE_MARKER)
            && entry.path().is_file()
    })
}

fn fold_key(raw: &str) -> String {
    raw.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn match_key(raw: &str) -> Option<&'static RecompModProfile> {
    let needle = fold_key(raw);
    if needle.is_empty() {
        return None;
    }
    PROFILES.iter().find(|profile| {
        fold_key(profile.id) == needle
            || profile
                .aliases
                .iter()
                .any(|alias| fold_key(alias) == needle)
    })
}

fn match_game_dir(game_dir: &Path) -> Option<&'static RecompModProfile> {
    let read = std::fs::read_dir(game_dir).ok()?;
    let names: Vec<String> = read
        .flatten()
        .filter(|entry| entry.path().is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    if names.is_empty() {
        return None;
    }
    PROFILES.iter().find(|profile| {
        profile
            .dir_markers
            .iter()
            .any(|marker| names.iter().any(|name| name.eq_ignore_ascii_case(marker)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_package_detection_is_case_insensitive_and_strict() {
        assert!(is_standalone_package(Path::new("cool_mod.nrm")));
        assert!(is_standalone_package(Path::new("/tmp/HD_TEXTURES.OTR")));
        assert!(is_standalone_package(Path::new("dir/Pack.O2R")));
        assert!(!is_standalone_package(Path::new(".nrm")));
        assert!(!is_standalone_package(Path::new("archive.zip")));
        assert!(!is_standalone_package(Path::new("mod.nrm.zip")));
        assert!(!is_standalone_package(Path::new("")));
    }

    #[test]
    fn lookup_profile_matches_app_name_title_and_dir_markers() {
        let zelda = lookup_profile("zelda64recomp", "Majora's Mask", None).unwrap();
        assert_eq!(zelda.id, "zelda64recomp");
        assert_eq!(zelda.loader, RecompLoaderKind::Nrm);
        assert_eq!(zelda.gamebanana_game_id, Some(21763));
        assert!(zelda.supports_portable_marker);

        let mm_alias = lookup_profile("majoras-mask-recomp", "Custom", None).unwrap();
        assert_eq!(mm_alias.id, "zelda64recomp");

        let soh = lookup_profile("custom-id", "Ship of Harkinian", None).unwrap();
        assert_eq!(soh.id, "shipwright");
        assert_eq!(soh.loader, RecompLoaderKind::OtrO2r);
        assert_eq!(soh.gamebanana_game_id, Some(16121));

        let two_ship = lookup_profile("2ship", "", None).unwrap();
        assert_eq!(two_ship.id, "2ship2harkinian");
        assert_eq!(two_ship.gamebanana_game_id, Some(20371));

        let unleashed = lookup_profile("sideloaded", "Sonic Unleashed: Recompiled", None).unwrap();
        assert_eq!(unleashed.id, "unleashedrecomp");
        assert_eq!(unleashed.loader, RecompLoaderKind::ModFolder);
        assert_eq!(unleashed.gamebanana_game_id, Some(21975));

        let spaghetti = lookup_profile("spaghettikart", "", None).unwrap();
        assert_eq!(spaghetti.gamebanana_game_id, Some(22970));

        // Fallback entries resolve profile cleanly with `None` GameBanana id.
        let banjo = lookup_profile("banjorecomp", "", None).unwrap();
        assert_eq!(banjo.loader, RecompLoaderKind::Nrm);
        assert_eq!(banjo.gamebanana_game_id, None);
        assert_eq!(banjo.gamebanana_search_name, Some("Banjo: Recompiled"));

        let sf64 = lookup_profile("starfox64recomp", "", None).unwrap();
        assert_eq!(sf64.loader, RecompLoaderKind::Nrm);
        assert_eq!(sf64.gamebanana_game_id, None);

        // Non-recomp games return None (and "Starship Troopers" must not match "starship").
        assert!(lookup_profile("skyrimse", "The Elder Scrolls V: Skyrim", None).is_none());
        assert!(lookup_profile("st_ex", "Starship Troopers: Extermination", None).is_none());

        // Game directory marker fallback for manually sideloaded installs.
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("soh.o2r"), b"stub").unwrap();
        let by_dir = lookup_profile("manual-123", "My OOT Copy", Some(tmp.path())).unwrap();
        assert_eq!(by_dir.id, "shipwright");
    }

    #[test]
    fn n64recomp_portable_marker_is_case_insensitive_file_only() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(!is_n64recomp_portable(tmp.path()));

        // A directory named `portable.txt` does not count.
        std::fs::create_dir(tmp.path().join("portable.txt")).unwrap();
        assert!(!is_n64recomp_portable(tmp.path()));
        std::fs::remove_dir(tmp.path().join("portable.txt")).unwrap();

        // Mixed-case file counts.
        std::fs::write(tmp.path().join("Portable.TXT"), b"").unwrap();
        assert!(is_n64recomp_portable(tmp.path()));
    }

    #[test]
    fn all_profiles_have_unique_ids_and_non_empty_aliases() {
        let mut seen = std::collections::HashSet::new();
        for profile in PROFILES {
            assert!(
                seen.insert(profile.id),
                "duplicate profile id {}",
                profile.id
            );
            assert!(!profile.aliases.is_empty());
            assert!(!profile.mods_dir.is_empty());
        }
    }
}
