// SPDX-License-Identifier: GPL-3.0-or-later
//! Pre-CASC classic Battle.net games: Diablo II (2000) and Lord of Destruction.
//!
//! These games are distributed outside the TACT/Ribbit version service as
//! legacy Blizzard downloader stubs pointing to piece-based HTTP archives
//! containing an `Installer Tome.mpq`. This module provides:
//! - static catalog definitions, locale lists, and local install detection;
//! - [`CdKey`] validation and redacted handling (never logged or serialized);
//! - [`key`]: Diablo II's MPQ CD-key / owner encryption scheme;
//! - [`mpq`]: clean-room MPQ v0/v1 archive reader and v0 file injector;
//! - [`installer`]: async piece downloader (zero P2P) and MPQ unpacker/setup.

pub mod installer;
pub mod key;
pub mod mpq;
mod stub;

use std::fmt;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

/// Metadata for a classic pre-CASC Battle.net title or expansion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Classic {
    /// Internal product code (`"d2"` or `"d2lod"`).
    pub product: &'static str,
    /// Product code expected by Blizzard's legacy download endpoint (`"D2DV"` or `"D2XP"`).
    pub code: &'static str,
    /// Human-readable game title.
    pub title: &'static str,
    /// Default installation folder name.
    pub folder: &'static str,
    /// Marker file present only when this product is installed.
    pub file: &'static str,
    /// Base product required before this expansion can be installed.
    pub needs: Option<&'static str>,
    /// Conservative disk-space estimate in bytes (download + unpacked game in largest locale).
    pub space: u64,
    /// Target game MPQ archive that receives `parts`, `key_file`, and [`OWNER_FILE`].
    pub container: &'static str,
    /// Folder inside `Installer Tome.mpq` whose files are injected into `container`.
    pub parts: &'static str,
    /// Internal MPQ path where the encrypted CD key is stored.
    pub key_file: &'static str,
}

/// Supported pre-CASC classic products.
pub const ALL: [Classic; 2] = [
    Classic {
        product: "d2",
        code: "D2DV",
        title: "Diablo II",
        folder: "Diablo II",
        file: "d2data.mpq",
        needs: None,
        space: 3_600_000_000,
        container: "d2data.mpq",
        parts: "PC-100",
        key_file: "data\\global\\sfx\\cursor\\wavindx.wav",
    },
    Classic {
        product: "d2lod",
        code: "D2XP",
        title: "Diablo II: Lord of Destruction",
        folder: "Diablo II",
        file: "d2exp.mpq",
        needs: Some("d2"),
        space: 1_700_000_000,
        container: "d2char.mpq",
        parts: "PC-100x",
        key_file: "data\\global\\chars\\am\\cof\\amblxbow.cof",
    },
];

/// Internal MPQ path where the encrypted owner name is stored.
pub const OWNER_FILE: &str = "data\\global\\sfx\\cursor\\curindx.wav";

/// Staging folder inside the game directory while the base installer is downloading/unpacking.
pub const DOWNLOAD: &str = ".irori-classic-installer";

/// Staging folder inside the game directory while the expansion installer is downloading/unpacking.
pub const EXPANSION_DOWNLOAD: &str = ".irori-classic-installer-expansion";

/// Primary archive file inside the legacy Blizzard installer payload.
pub const TOME: &str = "Installer Tome.mpq";

/// Locales served by Blizzard's legacy downloader (others are refused by the server).
pub const LOCALES: [&str; 9] = [
    "deDE", "enGB", "enUS", "esES", "frFR", "itIT", "koKR", "plPL", "zhTW",
];

/// Primary game executable for Diablo II and Lord of Destruction.
pub const PROGRAM: &str = "Diablo II.exe";

/// Windows registry key under `Software` used by Diablo II.
pub const REGISTRY_KEY: &str = "Blizzard Entertainment\\Diablo II";

/// Windows registry value name storing the installation path.
pub const REGISTRY_VALUE: &str = "InstallPath";

/// Battle.net account page where users manage classic game CD keys.
pub const KEYS_PAGE: &str = "https://account.battle.net/games#classic-game-accounts";

/// Secondary binary containing the Windows `VS_FIXEDFILEINFO` version resource.
const GAME_EXE: &str = "Game.exe";

/// Identify a classic game from its localized Battle.net account page name.
///
/// Recognizes Diablo II (2000) and Lord of Destruction across English, Korean,
/// Traditional Chinese, and Simplified Chinese names while explicitly excluding
/// Diablo I, Diablo III, and Diablo II: Resurrected.
pub fn named(name: &str) -> Option<&'static Classic> {
    const DIABLO: [&str; 4] = ["diablo", "디아블로", "暗黑破壞神", "暗黑破坏神"];
    let cleaned: String = name
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '®' | '™' | '©'))
        .collect::<String>()
        .to_lowercase();
    let number = DIABLO
        .iter()
        .find_map(|prefix| cleaned.strip_prefix(prefix))?;
    let rest = number
        .strip_prefix("ii")
        .or_else(|| number.strip_prefix('2'))?;
    match rest {
        "" => find("d2"),
        _ if rest.starts_with('i') || rest.contains("resurrected") => None,
        _ => find("d2lod"),
    }
}

/// Validated 26-character Battle.net classic CD key.
///
/// Deliberately redacts its inner value in [`fmt::Debug`] and does not implement
/// `Display`, `Serialize`, or `Deserialize` so keys are never logged or cached.
#[derive(Clone, PartialEq, Eq)]
pub struct CdKey(String);

impl CdKey {
    /// Return the normalized uppercase 26-character CD key for MPQ encryption.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for CdKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CdKey(<redacted>)")
    }
}

/// Validate and normalize a 26-character Battle.net classic CD key.
///
/// Strips whitespace and hyphens, converts ASCII letters to uppercase, and
/// checks length and Blizzard's 25-character alphabet.
pub fn cd_key(typed: &str) -> Option<CdKey> {
    const ALPHABET: &str = "246789BCDEFGHJKMNPRTVWXYZ";
    let key: String = typed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    (key.len() == 26 && key.chars().all(|c| ALPHABET.contains(c))).then_some(CdKey(key))
}

/// Look up a classic product by product code (`"d2"` or `"d2lod"`, case-insensitive).
pub fn find(product: &str) -> Option<&'static Classic> {
    let trimmed = product.trim();
    ALL.iter()
        .find(|classic| classic.product.eq_ignore_ascii_case(trimmed))
}

/// Return the expansion belonging to `product` (e.g. `"d2"` -> `Some(d2lod)`).
pub fn expansion_of(product: &str) -> Option<&'static Classic> {
    let trimmed = product.trim();
    ALL.iter().find(|classic| {
        classic
            .needs
            .is_some_and(|needed| needed.eq_ignore_ascii_case(trimmed))
    })
}

/// Returns `true` when `product` is a classic expansion rather than a standalone game.
pub fn is_expansion(product: &str) -> bool {
    find(product).is_some_and(|classic| classic.needs.is_some())
}

impl Classic {
    /// Staging folder inside `root` used while downloading and unpacking this product.
    pub fn download_in(&self, root: &Path) -> PathBuf {
        root.join(if self.needs.is_some() {
            EXPANSION_DOWNLOAD
        } else {
            DOWNLOAD
        })
    }

    /// Detect whether this classic product is installed in `dir`, returning the
    /// version from `Game.exe`'s `VS_FIXEDFILEINFO` (or empty string if absent).
    pub fn version_in(&self, dir: &Path) -> Option<String> {
        file_in(dir, self.file)?;
        file_in(dir, PROGRAM)?;
        let game = file_in(dir, GAME_EXE).and_then(|path| fs::read(path).ok());
        Some(
            game.and_then(|bytes| file_version(&bytes))
                .unwrap_or_default(),
        )
    }
}

/// Find a direct child file named `name` inside `dir`, matching case-insensitively.
pub fn file_in(dir: &Path, name: &str) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.is_file() {
        return Some(exact);
    }
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .is_some_and(|found| found.to_string_lossy().eq_ignore_ascii_case(name))
                && path.is_file()
        })
}

/// Extract the four-part version number from a PE `VS_FIXEDFILEINFO` structure.
fn file_version(program: &[u8]) -> Option<String> {
    const SIGNATURE: [u8; 4] = 0xfeef_04bd_u32.to_le_bytes();
    let at = program.windows(4).position(|bytes| bytes == SIGNATURE)?;
    let half = |offset: usize| -> Option<u16> {
        let start = at.checked_add(offset)?;
        let end = start.checked_add(2)?;
        let bytes = program.get(start..end)?;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    };
    Some(format!(
        "{}.{}.{}.{}",
        half(10)?,
        half(8)?,
        half(14)?,
        half(12)?
    ))
}

/// Cross-platform positional file read/write helpers (zero `unsafe`).
pub(crate) mod io_at {
    use super::{File, io};

    #[cfg(unix)]
    pub(crate) fn read_exact_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<()> {
        use std::os::unix::fs::FileExt as _;
        file.read_exact_at(buf, offset)
    }

    #[cfg(unix)]
    pub(crate) fn write_all_at(file: &File, buf: &[u8], offset: u64) -> io::Result<()> {
        use std::os::unix::fs::FileExt as _;
        file.write_all_at(buf, offset)
    }

    #[cfg(windows)]
    pub(crate) fn read_exact_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<()> {
        use std::os::windows::fs::FileExt as _;
        let mut done = 0usize;
        while done < buf.len() {
            let pos = offset.checked_add(done as u64).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "file offset overflow")
            })?;
            let chunk = buf.get_mut(done..).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "read slice out of bounds")
            })?;
            match file.seek_read(chunk, pos) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "failed to fill whole buffer",
                    ));
                }
                Ok(n) => done += n,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    #[cfg(windows)]
    pub(crate) fn write_all_at(file: &File, buf: &[u8], offset: u64) -> io::Result<()> {
        use std::os::windows::fs::FileExt as _;
        let mut done = 0usize;
        while done < buf.len() {
            let pos = offset.checked_add(done as u64).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "file offset overflow")
            })?;
            let chunk = buf.get(done..).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "write slice out of bounds")
            })?;
            match file.seek_write(chunk, pos) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "failed to write whole buffer",
                    ));
                }
                Ok(n) => done += n,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_classic_installation_and_version_case_insensitively() {
        let dir = tempfile::tempdir().expect("tempdir");
        let game = find("d2").expect("d2");
        let expansion = find("d2lod").expect("d2lod");

        assert_eq!(game.version_in(dir.path()), None);
        fs::write(dir.path().join("D2DATA.MPQ"), b"").expect("d2data");
        fs::write(dir.path().join("Diablo II.exe"), b"").expect("exe");
        assert_eq!(game.version_in(dir.path()).as_deref(), Some(""));
        assert_eq!(expansion.version_in(dir.path()), None);

        let mut program = b"MZ......".to_vec();
        program.extend(0xfeef_04bd_u32.to_le_bytes());
        for half in [0u16, 1, 14, 1, 71, 3] {
            program.extend(half.to_le_bytes());
        }
        fs::write(dir.path().join("game.exe"), program).expect("game.exe");
        fs::write(dir.path().join("d2exp.mpq"), b"").expect("d2exp");
        assert_eq!(game.version_in(dir.path()).as_deref(), Some("1.14.3.71"));
        assert_eq!(
            expansion.version_in(dir.path()).as_deref(),
            Some("1.14.3.71")
        );
    }

    #[test]
    fn identifies_localized_account_names_without_false_positives() {
        let product = |name| named(name).map(|classic| classic.product);
        for name in [
            "Diablo®\u{a0}II",
            "DIABLO II",
            "디아블로 II",
            "暗黑破壞神2",
            "暗黑破坏神II",
        ] {
            assert_eq!(product(name), Some("d2"), "{name}");
        }
        for name in [
            "Diablo®\u{a0}II: Lord of Destruction®",
            "디아블로 II: 파괴의 군주",
            "暗黑破壞神2：毀滅之王",
        ] {
            assert_eq!(product(name), Some("d2lod"), "{name}");
        }
        for name in [
            "Diablo®",
            "Diablo® III",
            "Diablo® II: Resurrected™",
            "Warcraft II",
            "StarCraft®",
        ] {
            assert_eq!(product(name), None, "{name}");
        }
    }

    #[test]
    fn cd_key_normalizes_validates_and_redacts_debug() {
        let key = "2468BCDFGHJKMNPRTVWXZ24678";
        let parsed = cd_key(key).expect("valid key");
        assert_eq!(parsed.reveal(), key);
        assert!(!format!("{parsed:?}").contains("2468"));
        assert!(format!("{parsed:?}").contains("redacted"));
        assert_eq!(
            cd_key(" 2468bc-dfghjk-mnprtv-wxz2-4678\n")
                .expect("hyphenated")
                .reveal(),
            key
        );
        let short = key.get(1..).expect("short slice");
        assert_eq!(cd_key(short), None);
        assert_eq!(cd_key(&key.replace('Z', "0")), None);
        assert_eq!(cd_key(""), None);
    }

    #[test]
    fn expansion_relationships_are_consistent() {
        assert_eq!(expansion_of("d2").map(|c| c.product), Some("d2lod"));
        assert_eq!(expansion_of("d2lod"), None);
        assert!(!is_expansion("d2"));
        assert!(is_expansion("d2lod"));
        assert!(!is_expansion("osi"));
        assert_eq!(find("osi"), None);
    }
}
