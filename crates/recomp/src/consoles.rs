//! Canonical console/origin identifiers shared across RecompLauncher and Quiver catalogs.

/// `(canonical_id, display_name, aliases)`
const CONSOLES: &[(&str, &str, &[&str])] = &[
    ("nes", "NES", &["famicom"]),
    ("snes", "Super Nintendo", &["sfc", "super famicom"]),
    ("n64", "Nintendo 64", &["nintendo 64", "nintendo64"]),
    ("gc", "GameCube", &["gcn", "ngc", "gamecube"]),
    ("wii", "Wii", &[]),
    ("wiiu", "Wii U", &["wii u"]),
    ("switch", "Nintendo Switch", &["ns", "nx"]),
    ("switch2", "Nintendo Switch 2", &[]),
    ("gb", "Game Boy", &["game boy"]),
    ("gbc", "Game Boy Color", &["game boy color"]),
    ("gba", "Game Boy Advance", &["game boy advance"]),
    ("vb", "Virtual Boy", &["virtual boy"]),
    ("ds", "Nintendo DS", &["nds", "nintendo ds"]),
    ("3ds", "Nintendo 3DS", &["nintendo 3ds"]),
    ("ps1", "PlayStation", &["psx", "playstation"]),
    ("ps2", "PlayStation 2", &["playstation 2"]),
    ("ps3", "PlayStation 3", &["playstation 3"]),
    ("ps4", "PlayStation 4", &["playstation 4"]),
    ("ps5", "PlayStation 5", &["playstation 5"]),
    ("psp", "PSP", &[]),
    ("vita", "PS Vita", &["psvita", "ps vita"]),
    ("xbox", "Xbox", &["og xbox"]),
    ("x360", "Xbox 360", &["xbox360", "xbox 360"]),
    ("xone", "Xbox One", &["xbox one"]),
    ("xseries", "Xbox Series X|S", &["xsx", "xbox series"]),
    ("sms", "Master System", &["master system"]),
    (
        "genesis",
        "Mega Drive / Genesis",
        &["gen", "md", "megadrive", "mega drive"],
    ),
    ("segacd", "Sega CD", &["mega-cd", "megacd"]),
    ("s32x", "Sega 32X", &["32x"]),
    ("gg", "Game Gear", &["game gear"]),
    ("saturn", "Sega Saturn", &[]),
    ("dc", "Dreamcast", &["dreamcast"]),
    ("pce", "TurboGrafx-16", &["tg16", "pc engine"]),
    ("cdi", "CD-i", &["cd-i"]),
    ("3do", "3DO", &[]),
    ("amiga", "Amiga", &["ami"]),
    ("atari2600", "Atari 2600", &["2600"]),
    ("arcade", "Arcade", &["mame"]),
    ("pc", "PC", &["dos", "windows"]),
];

/// Normalize a console/origin identifier across catalogs into a canonical id.
/// Unknown non-empty identifiers are returned lowercased as-is so future
/// catalog origins stay intact.
pub fn canonical(raw: &str) -> String {
    let low = raw.trim().to_ascii_lowercase();
    if low.is_empty() {
        return String::new();
    }
    for &(id, _, aliases) in CONSOLES {
        if id == low || aliases.contains(&low.as_str()) {
            return id.to_owned();
        }
    }
    low
}

/// Canonical display name for a console/origin id, when known.
pub fn display_name(raw: &str) -> Option<&'static str> {
    let low = raw.trim().to_ascii_lowercase();
    if low.is_empty() {
        return None;
    }
    CONSOLES
        .iter()
        .find(|&&(id, _, aliases)| id == low || aliases.contains(&low.as_str()))
        .map(|&(_, name, _)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_known_aliases_across_catalogs() {
        for (raw, expected) in [
            ("gcn", "gc"),
            ("NDS", "ds"),
            ("og xbox", "xbox"),
            ("dreamcast", "dc"),
            ("gen", "genesis"),
            ("xsx", "xseries"),
            ("32x", "s32x"),
            ("ami", "amiga"),
            ("n64", "n64"),
            ("future-console", "future-console"),
        ] {
            assert_eq!(canonical(raw), expected, "raw={raw}");
        }
        assert_eq!(display_name("gcn"), Some("GameCube"));
        assert_eq!(display_name("x360"), Some("Xbox 360"));
        assert_eq!(display_name("future-console"), None);
    }
}
