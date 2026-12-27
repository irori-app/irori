//! Links of other programs' schemes (`ddnet:[::1]:8303`, a Windows client's
//! `someapp://join/…`) that the user points at Irori: which ones Irori
//! forwards to a game's Wine prefix, and the Wine command that opens one
//! there, where the Windows program that registered the scheme takes it.

use crate::prefix::{WineCommand, WineContext};

/// Schemes never forwarded to a prefix: Irori's own links (and the ones it
/// takes from Heroic, Lutris, Nexus Mods and Thunderstore), BitTorrent
/// `magnet:` links, local files (a Windows file opens through `windows_file`
/// instead), web pages, which belong in the user's browser and not in a Wine
/// one, and a browser's internal schemes, which no program registers.
const KEPT: &[&str] = &[
    "irori",
    "heroic",
    "lutris",
    "nxm",
    "ror2mm",
    "magnet",
    "file",
    "http",
    "https",
    "about",
    "blob",
    "data",
    "javascript",
];

/// Longest link forwarded. Windows programs rarely take more than a few
/// hundred characters; anything far longer is not a link a person opened.
pub const MAX_LEN: usize = 4096;

/// The scheme of an argument that starts like a URI (RFC 3986: a letter,
/// then letters, digits, `+`, `-` or `.`, then `:`), lower case. A single
/// letter is a Windows drive (`C:\Games`), not a scheme, and paths, flags
/// and commands have none.
pub fn scheme(arg: &str) -> Option<String> {
    let (scheme, _) = arg.split_once(':')?;
    let mut chars = scheme.chars();
    let starts_with_letter = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    (starts_with_letter
        && scheme.len() >= 2
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
    .then(|| scheme.to_ascii_lowercase())
}

/// Whether Irori forwards this link to a game's Wine prefix: it has a scheme
/// Irori doesn't open itself, something after the scheme, and nothing a URI
/// never holds (spaces, quotes, control characters), so Wine's `start`
/// reads it as the one link it is. Reads nothing from disk.
pub fn is_forwarded_uri(arg: &str) -> bool {
    let Some(scheme) = scheme(arg) else {
        return false;
    };
    let Some(rest) = arg.get(scheme.len() + 1..) else {
        return false;
    };
    !KEPT.contains(&scheme.as_str())
        && !rest.is_empty()
        && arg.len() <= MAX_LEN
        && !arg
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"')
}

/// The command that opens `uri` in a prefix: Wine's `start`, which hands it
/// to the program the prefix registered for its scheme. The link is one
/// argument and never passes through a shell.
///
/// Proton runs it with `runinprefix` and `start /wait`, so the command lasts
/// as long as the program it reaches; under umu, `UMU_CONTAINER_NSENTER`
/// joins the Steam runtime container of a game already running in that
/// prefix instead of starting a second one, so a running game's client gets
/// the link.
pub fn wine_command(wc: &WineContext, uri: &str) -> WineCommand {
    let mut cmd = if wc.is_proton() {
        let mut cmd = WineCommand::new(["start", "/wait", uri]);
        cmd.verb = "runinprefix";
        cmd
    } else {
        WineCommand::new(["start", uri])
    };
    if wc.uses_umu {
        cmd.env.insert("UMU_CONTAINER_NSENTER".into(), "1".into());
    }
    cmd
}

#[cfg(test)]
#[path = "windows_uri_tests.rs"]
mod tests;
