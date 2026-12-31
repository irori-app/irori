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
    ("saturn", "Sega Saturn", &["sega saturn"]),
    ("dc", "Dreamcast", &["dreamcast"]),
    ("pce", "TurboGrafx-16", &["tg16", "pc engine"]),
    ("neogeo", "Neo Geo", &["neo geo", "neo-geo"]),
    ("cdi", "CD-i", &["cd-i"]),
    ("3do", "3DO", &[]),
    ("amiga", "Amiga", &["ami"]),
    ("msx", "MSX", &["msx2"]),
    (
        "c64",
        "Commodore 64",
        &["commodore 64", "commodore 64/8-bit"],
    ),
    ("zxspectrum", "ZX Spectrum", &["zx spectrum"]),
    ("atari2600", "Atari 2600", &["2600"]),
    ("arcade", "Arcade", &["mame"]),
    ("pc", "PC", &["dos", "windows", "pc (windows)", "pc (dos)"]),
    ("mac", "Mac", &["macos", "mac os"]),
    ("mobile", "Mobile", &["android", "ios"]),
];

/// Return the static canonical id if `raw` matches a known console or alias,
/// without allocating.
pub(crate) fn canonical_known(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    CONSOLES
        .iter()
        .find(|&&(id, _, aliases)| {
            id.eq_ignore_ascii_case(trimmed)
                || aliases.iter().any(|a| a.eq_ignore_ascii_case(trimmed))
        })
        .map(|&(id, _, _)| id)
}

/// Normalize a console/origin identifier across catalogs into a canonical id.
/// Unknown non-empty identifiers are returned lowercased as-is so future
/// catalog origins stay intact.
pub fn canonical(raw: &str) -> String {
    if let Some(id) = canonical_known(raw) {
        return id.to_owned();
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        String::new()
    } else {
        trimmed.to_ascii_lowercase()
    }
}

/// Canonical display name for a console/origin id, when known.
pub fn display_name(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    CONSOLES
        .iter()
        .find(|&&(id, _, aliases)| {
            id.eq_ignore_ascii_case(trimmed)
                || aliases.iter().any(|a| a.eq_ignore_ascii_case(trimmed))
        })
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
            ("Sega Saturn", "saturn"),
            ("Commodore 64/8-bit", "c64"),
            ("ZX Spectrum", "zxspectrum"),
            ("Neo Geo", "neogeo"),
            ("MSX", "msx"),
            ("Mac", "mac"),
            ("Mobile", "mobile"),
            ("future-console", "future-console"),
        ] {
            assert_eq!(canonical(raw), expected, "raw={raw}");
        }
        assert_eq!(display_name("gcn"), Some("GameCube"));
        assert_eq!(display_name("x360"), Some("Xbox 360"));
        assert_eq!(display_name("future-console"), None);
    }
}
