//! Store backend identifiers (`Runner`), composite game keys (`GameId`), and
//! target install platforms (`InstallPlatform`).
//!
//! [`Runner`] serializes with Heroic's lowercase IDs (`legendary`, `nile`,
//! `gog`, ...) so imported configs and saved per-game files remain stable. Never
//! rename existing serialized IDs; map aliases only inside [`Runner::from_id`].

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The store backend a game belongs to. Serialized with Heroic's runner names so
/// Heroic config files import unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Runner {
    /// Epic Games Store (`legendary` is its id in Heroic-compatible data).
    Legendary,
    /// GOG.
    Gog,
    /// Amazon Games (`nile` is its id in Heroic-compatible data).
    Nile,
    /// ZOOM Platform, driven through its HTTP API.
    Zoom,
    /// itch.io, driven through its public API with the user's API key.
    Itch,
    /// Game Jolt, driven through its site API with the user's session cookie.
    GameJolt,
    /// Microsoft Store and PC Game Pass games (GDK packages), installed and
    /// played through Wine with Irori's own Microsoft account, licence and
    /// package code. Linux only.
    Xbox,
    /// Games installed by the Steam client on this computer. Read-only:
    /// Steam installs, updates and starts them.
    Steam,
    /// Apps the user added manually.
    Sideload,
    /// Console and retro games in the user's ROM folders, played with
    /// emulators.
    Emulation,
    /// Games of official third-party launchers (Battle.net, EA app, Ubisoft
    /// Connect, Rockstar). Read-only: the launcher installs and updates them.
    Launchers,
    /// Native PC recompilations installed from official GitHub releases.
    Recomp,
    /// PlayStation Network library (read-only: tracks console games and playtime).
    Psn,
}

impl Runner {
    pub const ALL: [Runner; 13] = [
        Runner::Legendary,
        Runner::Gog,
        Runner::Nile,
        Runner::Zoom,
        Runner::Itch,
        Runner::GameJolt,
        Runner::Xbox,
        Runner::Steam,
        Runner::Sideload,
        Runner::Emulation,
        Runner::Launchers,
        Runner::Recomp,
        Runner::Psn,
    ];

    /// Stable identifier used in paths, IDs and config keys.
    pub fn id(self) -> &'static str {
        match self {
            Runner::Legendary => "legendary",
            Runner::Gog => "gog",
            Runner::Nile => "nile",
            Runner::Zoom => "zoom",
            Runner::Itch => "itch",
            Runner::GameJolt => "gamejolt",
            Runner::Xbox => "xbox",
            Runner::Steam => "steam",
            Runner::Sideload => "sideload",
            Runner::Emulation => "emulation",
            Runner::Launchers => "launchers",
            Runner::Recomp => "recomp",
            Runner::Psn => "psn",
        }
    }

    /// Store name as users know it.
    pub fn store_name(self) -> &'static str {
        match self {
            Runner::Legendary => "Epic Games",
            Runner::Gog => "GOG",
            Runner::Nile => "Amazon Games",
            Runner::Zoom => "ZOOM Platform",
            Runner::Itch => "itch.io",
            Runner::GameJolt => "Game Jolt",
            Runner::Xbox => "Xbox",
            Runner::Steam => "Steam",
            Runner::Sideload => "Added manually",
            Runner::Emulation => "Emulated",
            Runner::Launchers => "Other launchers",
            Runner::Recomp => "Recomp",
            Runner::Psn => "PlayStation Network",
        }
    }

    /// Short store label for badges.
    pub fn short_name(self) -> &'static str {
        match self {
            Runner::Legendary => "Epic",
            Runner::Gog => "GOG",
            Runner::Nile => "Amazon",
            Runner::Zoom => "ZOOM",
            Runner::Itch => "itch.io",
            Runner::GameJolt => "Game Jolt",
            Runner::Xbox => "Xbox",
            Runner::Steam => "Steam",
            Runner::Sideload => "Other",
            Runner::Emulation => "Emulated",
            Runner::Launchers => "Launchers",
            Runner::Recomp => "Recomp",
            Runner::Psn => "PSN",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "legendary" | "epic" => Runner::Legendary,
            "gog" => Runner::Gog,
            "nile" | "amazon" => Runner::Nile,
            "zoom" => Runner::Zoom,
            "itch" | "itchio" => Runner::Itch,
            "gamejolt" | "game_jolt" | "game-jolt" => Runner::GameJolt,
            "xbox" | "msstore" | "gamepass" => Runner::Xbox,
            "steam" => Runner::Steam,
            "sideload" => Runner::Sideload,
            "emulation" => Runner::Emulation,
            "launchers" => Runner::Launchers,
            "recomp" | "recomps" => Runner::Recomp,
            "psn" | "playstation" => Runner::Psn,
            _ => return None,
        })
    }

    /// Whether this store has an account to log in to.
    pub fn has_account(self) -> bool {
        !matches!(
            self,
            Runner::Sideload
                | Runner::Steam
                | Runner::Emulation
                | Runner::Launchers
                | Runner::Recomp
        )
    }

    /// Whether logging in is optional: the store lists what this computer
    /// has without an account and adds the account's games with one (Steam).
    pub fn has_optional_account(self) -> bool {
        matches!(self, Runner::Steam)
    }

    /// Whether Irori installs, updates, repairs, moves and removes this
    /// store's games. Steam and third-party launchers own their installs;
    /// read-only sources (PlayStation Network) track library entries only.
    pub fn manages_installs(self) -> bool {
        !matches!(self, Runner::Steam | Runner::Launchers | Runner::Psn)
    }

    /// Whether this store is a read-only catalog source (no installs, launches,
    /// or external PC client actions).
    pub fn is_read_only(self) -> bool {
        matches!(self, Runner::Psn)
    }

    /// Whether an external PC client handles install/verify/uninstall actions
    /// for this store's games (`Steam`, third-party `Launchers`).
    pub fn has_client(self) -> bool {
        matches!(self, Runner::Steam | Runner::Launchers)
    }

    /// Whether this store implements native first-launch preparation steps
    /// (`Store::prepare`: prerequisites, setup commands, or post-install
    /// redistributables) independently of Wine prefix creation.
    pub fn has_store_prepare(self) -> bool {
        matches!(self, Runner::Legendary | Runner::Gog | Runner::Nile)
    }
}

impl fmt::Display for Runner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.store_name())
    }
}

/// Platform of a game build. Stores spell these differently ("Windows",
/// "windows", "Win32", "osx", "Mac", "linux"); deserialization accepts all of
/// them and serialization writes Heroic's canonical spelling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum InstallPlatform {
    #[default]
    Windows,
    Linux,
    Mac,
    /// A web game opened in the browser (sideloaded browser apps).
    Browser,
}

impl InstallPlatform {
    pub fn as_str(self) -> &'static str {
        match self {
            InstallPlatform::Windows => "windows",
            InstallPlatform::Linux => "linux",
            InstallPlatform::Mac => "osx",
            InstallPlatform::Browser => "Browser",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            InstallPlatform::Windows => "Windows",
            InstallPlatform::Linux => "Linux",
            InstallPlatform::Mac => "macOS",
            InstallPlatform::Browser => "Browser",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "windows" | "win32" | "win64" | "win" => InstallPlatform::Windows,
            "linux" => InstallPlatform::Linux,
            "mac" | "osx" | "macos" => InstallPlatform::Mac,
            "browser" => InstallPlatform::Browser,
            _ => return None,
        })
    }

    /// Whether running this build on the current host needs a Wine layer.
    pub fn needs_wine(self) -> bool {
        crate::HostPlatform::current().needs_wine(self)
    }
}

impl Serialize for InstallPlatform {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for InstallPlatform {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(InstallPlatform::parse(&s).unwrap_or_default())
    }
}

impl fmt::Display for InstallPlatform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Stack-backed `<runner>:<app_name>` key for zero-allocation lookups in
/// `String`-keyed maps and sets; falls back to heap allocation only when the
/// formatted key exceeds 96 UTF-8 bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameKey {
    Inline { buf: [u8; 96], len: u8 },
    Heap(String),
}

impl GameKey {
    pub fn from_parts(runner: Runner, app_name: &str) -> Self {
        let prefix = runner.id().as_bytes();
        let app = app_name.as_bytes();
        let total = prefix.len().saturating_add(1).saturating_add(app.len());
        if total <= 96 {
            let mut buf = [0u8; 96];
            if let Some(slot) = buf.get_mut(..prefix.len()) {
                slot.copy_from_slice(prefix);
            }
            if let Some(sep) = buf.get_mut(prefix.len()) {
                *sep = b':';
            }
            if let Some(slot) = buf.get_mut(prefix.len() + 1..total) {
                slot.copy_from_slice(app);
            }
            return Self::Inline {
                buf,
                len: total as u8,
            };
        }
        Self::Heap(format!("{}:{app_name}", runner.id()))
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::Inline { buf, len } => buf
                .get(..usize::from(*len))
                .and_then(|bytes| std::str::from_utf8(bytes).ok())
                .unwrap_or(""),
            Self::Heap(s) => s.as_str(),
        }
    }
}

impl std::ops::Deref for GameKey {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for GameKey {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for GameKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Stable identity of a game across stores: the runner plus the store's app name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct GameId {
    pub runner: Runner,
    pub app_name: Arc<str>,
}

impl GameId {
    pub fn new(runner: Runner, app_name: impl Into<Arc<str>>) -> Self {
        Self {
            runner,
            app_name: app_name.into(),
        }
    }

    /// `runner:app_name`, used as element IDs and log/file keys.
    pub fn key(&self) -> String {
        format!("{}:{}", self.runner.id(), self.app_name)
    }

    /// Borrowable `runner:app_name` key without heap allocation for typical IDs.
    pub fn key_str(&self) -> GameKey {
        GameKey::from_parts(self.runner, &self.app_name)
    }
}

impl fmt::Display for GameId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.runner.id(), self.app_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_accepts_store_spellings() {
        for (s, p) in [
            ("Windows", InstallPlatform::Windows),
            ("Win32", InstallPlatform::Windows),
            ("linux", InstallPlatform::Linux),
            ("osx", InstallPlatform::Mac),
            ("Mac", InstallPlatform::Mac),
            ("Browser", InstallPlatform::Browser),
        ] {
            let json = format!("\"{s}\"");
            assert_eq!(serde_json::from_str::<InstallPlatform>(&json).unwrap(), p);
        }
    }

    #[test]
    fn runner_roundtrip() {
        for r in Runner::ALL {
            let json = serde_json::to_string(&r).unwrap();
            assert_eq!(json, format!("\"{}\"", r.id()));
            assert_eq!(serde_json::from_str::<Runner>(&json).unwrap(), r);
        }
    }

    #[test]
    fn psn_is_read_only_without_client_or_installs() {
        assert_eq!(Runner::from_id("psn"), Some(Runner::Psn));
        assert_eq!(Runner::from_id("playstation"), Some(Runner::Psn));
        assert!(Runner::Psn.is_read_only());
        assert!(!Runner::Psn.has_client());
        assert!(!Runner::Psn.manages_installs());
        assert!(Runner::Psn.has_account());
        assert!(!Runner::Psn.has_optional_account());

        assert!(!Runner::Steam.is_read_only());
        assert!(Runner::Steam.has_client());
        assert!(!Runner::Launchers.is_read_only());
        assert!(Runner::Launchers.has_client());
        assert!(!Runner::Gog.is_read_only());
        assert!(!Runner::Gog.has_client());
        assert!(Runner::Gog.manages_installs());
    }

    #[test]
    fn game_key_inline_and_heap_match_key() {
        let short = GameId::new(Runner::Legendary, "baldursgate3");
        let k = short.key_str();
        assert!(matches!(k, GameKey::Inline { .. }));
        assert_eq!(k.as_str(), short.key());

        let long_app = "a".repeat(120);
        let long = GameId::new(Runner::Emulation, long_app.as_str());
        let lk = long.key_str();
        assert!(matches!(lk, GameKey::Heap(_)));
        assert_eq!(lk.as_str(), long.key());
    }

    #[test]
    fn only_manifested_stores_have_native_store_prepare() {
        for runner in Runner::ALL {
            let expected = matches!(runner, Runner::Legendary | Runner::Gog | Runner::Nile);
            assert_eq!(
                runner.has_store_prepare(),
                expected,
                "unexpected has_store_prepare for {runner:?}"
            );
        }
    }
}
