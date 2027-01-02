// SPDX-License-Identifier: GPL-3.0-or-later
//! Declarative compatibility metadata for known Battle.net products.
//!
//! Documents anti-cheat status (Ricochet Anti-Cheat titles blocked on Linux),
//! sign-in behavior (in-game login vs mandatory auto-login requiring official
//! launcher fallback in "Services off" mode), native macOS build availability,
//! and official launcher `--exec="launch <CODE>"` codes.

use serde::{Deserialize, Serialize};

/// Kernel or client anti-cheat status relevant to Linux/Wine compatibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AntiCheat {
    /// No Linux-blocking kernel anti-cheat.
    None,
    /// Activision Ricochet kernel-level anti-cheat (blocks Wine/Proton on Linux).
    Ricochet,
}

/// How the game authenticates when launched directly without a private `bgs`
/// login server connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginMode {
    /// The game shows its own in-game Battle.net sign-in screen when started directly.
    InGame,
    /// The game expects an auto-login token from the official Battle.net client
    /// and cannot sign in interactively without delegated launch fallback.
    MandatoryAutoLogin,
}

/// Declarative compatibility record for a known Battle.net product.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductCompat {
    /// NGDP / Ribbit product code (e.g. `wow`, `fenris`, `codhq`).
    pub product_code: &'static str,
    /// Primary installation UID in `product.db` (e.g. `prometheus`, `hs_beta`).
    pub uid: &'static str,
    /// Human-readable display title.
    pub title: &'static str,
    /// Code passed to `Battle.net.exe --exec="launch <CODE>"` for delegated launch.
    pub launch_code: &'static str,
    /// Anti-cheat system used by this title.
    pub anti_cheat: AntiCheat,
    /// Direct-launch authentication behavior under "Services off" mode.
    pub login_mode: LoginMode,
    /// Whether Blizzard ships a native macOS (`OSX`) build.
    pub native_macos: bool,
    /// Whether this title can run on Linux (via Wine/Proton).
    pub linux_compatible: bool,
    /// Short factual compatibility note.
    pub notes: &'static str,
}

/// Flags bundled into a single struct so `entry` stays concise without lint suppressions.
struct CompatFlags {
    anti_cheat: AntiCheat,
    login_mode: LoginMode,
    native_macos: bool,
    linux_compatible: bool,
}

const IN_GAME_WIN: CompatFlags = CompatFlags {
    anti_cheat: AntiCheat::None,
    login_mode: LoginMode::InGame,
    native_macos: false,
    linux_compatible: true,
};

const IN_GAME_MAC_WIN: CompatFlags = CompatFlags {
    anti_cheat: AntiCheat::None,
    login_mode: LoginMode::InGame,
    native_macos: true,
    linux_compatible: true,
};

const AUTO_LOGIN_WIN: CompatFlags = CompatFlags {
    anti_cheat: AntiCheat::None,
    login_mode: LoginMode::MandatoryAutoLogin,
    native_macos: false,
    linux_compatible: true,
};

const AUTO_LOGIN_MAC_WIN: CompatFlags = CompatFlags {
    anti_cheat: AntiCheat::None,
    login_mode: LoginMode::MandatoryAutoLogin,
    native_macos: true,
    linux_compatible: true,
};

const RICOCHET_WIN_ONLY: CompatFlags = CompatFlags {
    anti_cheat: AntiCheat::Ricochet,
    login_mode: LoginMode::MandatoryAutoLogin,
    native_macos: false,
    linux_compatible: false,
};

const fn entry(
    product_code: &'static str,
    uid: &'static str,
    title: &'static str,
    launch_code: &'static str,
    flags: CompatFlags,
    notes: &'static str,
) -> ProductCompat {
    ProductCompat {
        product_code,
        uid,
        title,
        launch_code,
        anti_cheat: flags.anti_cheat,
        login_mode: flags.login_mode,
        native_macos: flags.native_macos,
        linux_compatible: flags.linux_compatible,
        notes,
    }
}

/// Known Battle.net titles and their cross-platform compatibility characteristics.
pub const COMPAT_TABLE: &[ProductCompat] = &[
    // Warcraft
    entry(
        "wow",
        "wow",
        "World of Warcraft",
        "WoW",
        IN_GAME_MAC_WIN,
        "Native macOS build available; supports in-game login on all desktop platforms.",
    ),
    entry(
        "wow_classic",
        "wow_classic",
        "World of Warcraft Classic",
        "WoW_wow_classic",
        IN_GAME_MAC_WIN,
        "Native macOS build available; supports in-game login.",
    ),
    entry(
        "wow_classic_era",
        "wow_classic_era",
        "World of Warcraft Classic Era",
        "WoW_wow_classic_era",
        IN_GAME_MAC_WIN,
        "Native macOS build available; supports in-game login.",
    ),
    entry(
        "wow_anniversary",
        "wow_classic_anniversary",
        "World of Warcraft Anniversary",
        "WoW_wow_classic_era",
        IN_GAME_MAC_WIN,
        "Native macOS build available; supports in-game login.",
    ),
    entry(
        "wowt",
        "wow_ptr",
        "World of Warcraft PTR",
        "WoW_ptr",
        IN_GAME_MAC_WIN,
        "Public test realm with native macOS build and in-game login.",
    ),
    entry(
        "w3",
        "w3",
        "Warcraft III: Reforged",
        "W3",
        IN_GAME_MAC_WIN,
        "Native macOS build available; supports in-game login.",
    ),
    entry(
        "w1r",
        "w1r",
        "Warcraft I: Remastered",
        "W1R",
        IN_GAME_WIN,
        "Windows build; runs via Proton/Wine on Linux.",
    ),
    entry(
        "w2r",
        "w2r",
        "Warcraft II: Remastered",
        "W2R",
        IN_GAME_WIN,
        "Windows build; runs via Proton/Wine on Linux.",
    ),
    entry(
        "war1",
        "w1",
        "Warcraft: Orcs & Humans",
        "W1",
        IN_GAME_WIN,
        "Classic Windows/DOSBox build.",
    ),
    entry(
        "w2bn",
        "w2",
        "Warcraft II: Battle.net Edition",
        "W2BN",
        IN_GAME_WIN,
        "Classic Windows build.",
    ),
    entry(
        "gryphon",
        "gryphon",
        "Warcraft Rumble",
        "GRY",
        AUTO_LOGIN_WIN,
        "Requires auto-login via the official Battle.net client.",
    ),
    // Diablo
    entry(
        "fenris",
        "fenris",
        "Diablo IV",
        "Fen",
        AUTO_LOGIN_WIN,
        "Requires auto-login via the official Battle.net client when launched with Services off.",
    ),
    entry(
        "osi",
        "osi",
        "Diablo II: Resurrected",
        "OSI",
        AUTO_LOGIN_WIN,
        "Online play requires auto-login via the official Battle.net client.",
    ),
    entry(
        "d3",
        "diablo3",
        "Diablo III",
        "D3",
        IN_GAME_MAC_WIN,
        "Native macOS build available; supports in-game login.",
    ),
    entry(
        "anbs",
        "anbs",
        "Diablo Immortal",
        "ANBS",
        AUTO_LOGIN_WIN,
        "Windows build; requires auto-login via the official Battle.net client.",
    ),
    entry(
        "drtl",
        "d1",
        "Diablo",
        "D1",
        IN_GAME_WIN,
        "Classic Windows build.",
    ),
    entry(
        "d2",
        "d2",
        "Diablo II",
        "D2DV",
        IN_GAME_WIN,
        "Classic 2000 Windows build installed from Blizzard's legacy MPQ archive with a Battle.net CD key; runs via Wine/Proton on Linux.",
    ),
    entry(
        "d2lod",
        "d2lod",
        "Diablo II: Lord of Destruction",
        "D2XP",
        IN_GAME_WIN,
        "Classic expansion for Diablo II installed into the Diablo II folder with its Battle.net CD key.",
    ),
    // StarCraft
    entry(
        "s2",
        "s2",
        "StarCraft II",
        "S2",
        IN_GAME_MAC_WIN,
        "Native macOS build available; supports in-game login.",
    ),
    entry(
        "s1",
        "s1",
        "StarCraft: Remastered",
        "S1",
        IN_GAME_MAC_WIN,
        "Native macOS build available; supports in-game login.",
    ),
    // Overwatch, Hearthstone, Heroes, Arcade
    entry(
        "pro",
        "prometheus",
        "Overwatch 2",
        "Pro",
        IN_GAME_WIN,
        "Windows build; supports in-game login and runs via Proton on Linux.",
    ),
    entry(
        "hsb",
        "hs_beta",
        "Hearthstone",
        "WTCG",
        AUTO_LOGIN_MAC_WIN,
        "Native macOS build available; requires auto-login via the official Battle.net client.",
    ),
    entry(
        "hero",
        "heroes",
        "Heroes of the Storm",
        "Hero",
        IN_GAME_MAC_WIN,
        "Native macOS build available; supports in-game login.",
    ),
    entry(
        "rtro",
        "rtro",
        "Blizzard Arcade Collection",
        "RTRO",
        IN_GAME_WIN,
        "Windows build; runs offline/in-game without auto-login.",
    ),
    entry(
        "wlby",
        "wlby",
        "Crash Bandicoot 4: It's About Time",
        "WLBY",
        AUTO_LOGIN_WIN,
        "Windows build; requires Battle.net client launch.",
    ),
    // Call of Duty (Ricochet Anti-Cheat, Linux-incompatible)
    entry(
        "codhq",
        "codhq",
        "Call of Duty",
        "CODHQ",
        RICOCHET_WIN_ONLY,
        "Protected by Ricochet kernel anti-cheat; incompatible with Linux/Proton.",
    ),
    entry(
        "auks",
        "auks",
        "Call of Duty: Modern Warfare II",
        "AUKS",
        RICOCHET_WIN_ONLY,
        "Protected by Ricochet kernel anti-cheat; incompatible with Linux/Proton.",
    ),
    entry(
        "fore",
        "fore",
        "Call of Duty: Vanguard",
        "FORE",
        RICOCHET_WIN_ONLY,
        "Protected by Ricochet kernel anti-cheat; incompatible with Linux/Proton.",
    ),
    entry(
        "zeus",
        "zeus",
        "Call of Duty: Black Ops Cold War",
        "ZEUS",
        RICOCHET_WIN_ONLY,
        "Protected by Ricochet kernel anti-cheat; incompatible with Linux/Proton.",
    ),
    entry(
        "odin",
        "odin",
        "Call of Duty: Modern Warfare",
        "ODIN",
        RICOCHET_WIN_ONLY,
        "Protected by Ricochet kernel anti-cheat; incompatible with Linux/Proton.",
    ),
    entry(
        "viper",
        "viper",
        "Call of Duty: Black Ops 4",
        "VIPR",
        RICOCHET_WIN_ONLY,
        "Incompatible with Linux/Proton due to anti-cheat.",
    ),
    entry(
        "lazr",
        "lazarus",
        "Call of Duty: Modern Warfare 2 Campaign Remastered",
        "LAZR",
        AUTO_LOGIN_WIN,
        "Single-player campaign; requires Battle.net client launch.",
    ),
];

/// Look up compatibility metadata by product code, UID, or launch code (case-insensitive).
pub fn lookup(code_or_uid: &str) -> Option<&'static ProductCompat> {
    let key = code_or_uid.trim();
    if key.is_empty() {
        return None;
    }
    COMPAT_TABLE
        .iter()
        .find(|p| p.product_code.eq_ignore_ascii_case(key))
        .or_else(|| {
            COMPAT_TABLE
                .iter()
                .find(|p| p.uid.eq_ignore_ascii_case(key))
        })
        .or_else(|| {
            COMPAT_TABLE
                .iter()
                .find(|p| p.launch_code.eq_ignore_ascii_case(key))
        })
}

/// Returns `true` when this title is blocked on Linux (e.g. Ricochet Anti-Cheat).
pub fn is_linux_blocked(code_or_uid: &str) -> bool {
    lookup(code_or_uid).is_some_and(|entry| !entry.linux_compatible)
}

/// Returns `true` when this title uses Ricochet Anti-Cheat.
pub fn uses_ricochet(code_or_uid: &str) -> bool {
    lookup(code_or_uid).is_some_and(|entry| entry.anti_cheat == AntiCheat::Ricochet)
}

/// Returns `true` when this title requires mandatory auto-login via the official
/// Battle.net client when operating in "Services off" mode.
pub fn requires_auto_login(code_or_uid: &str) -> bool {
    lookup(code_or_uid).is_some_and(|entry| entry.login_mode == LoginMode::MandatoryAutoLogin)
}

/// Returns `true` when Blizzard ships a native macOS build for this title.
pub fn has_native_macos(code_or_uid: &str) -> bool {
    lookup(code_or_uid).is_some_and(|entry| entry.native_macos)
}

/// Official Battle.net client launch code (`--exec="launch <CODE>"`).
pub fn launch_code(code_or_uid: &str) -> Option<&'static str> {
    lookup(code_or_uid).map(|entry| entry.launch_code)
}

/// Canonical install UID recorded in `.product.db` for `product_code`.
pub fn install_uid(product_code: &str) -> String {
    if let Some(known) = lookup(product_code) {
        return known.uid.to_owned();
    }
    match product_code {
        "prot" => "prometheus_test".to_owned(),
        "herot" => "heroes_ptr".to_owned(),
        "d3t" => "diablo3_ptr".to_owned(),
        "drtl2" => "d1h".to_owned(),
        "fenristest" => "fenris_ptr".to_owned(),
        "fenrisb" => "fenris_beta".to_owned(),
        "osit" => "osi_test".to_owned(),
        "s1t" => "s1_ptr".to_owned(),
        "s2t" => "s2_ptr".to_owned(),
        "wowxptr" => "wow_ptr_x".to_owned(),
        other => other.replace('-', "_"),
    }
}

/// Map a FourCC program code (e.g. `"Fen"`, `"WTCG"`, `"WoW"`) to its NGDP product code.
pub fn product_for_program_code(code: &str) -> String {
    match code {
        "Fen" => "fenris".to_owned(),
        "WTCG" => "hsb".to_owned(),
        "GRY" => "gryphon".to_owned(),
        "D1" => "drtl".to_owned(),
        "W1" => "war1".to_owned(),
        "W2" => "w2bn".to_owned(),
        "LAZR" => "lazr".to_owned(),
        "VIPR" => "viper".to_owned(),
        other => other.to_ascii_lowercase(),
    }
}

/// Map an NGDP product code or install UID (e.g. `"hsb"`, `"fenris"`, `"wow_classic"`)
/// to its BGS FourCC program code (e.g. `"WTCG"`, `"Fen"`, `"WoW"`).
pub fn bgs_program_code(product_code: &str) -> String {
    let key = product_code.trim();
    let lower = key.to_ascii_lowercase();
    if lower.starts_with("wow") {
        return "WoW".to_owned();
    }
    match lower.as_str() {
        "hsb" | "hs_beta" | "wtcg" => "WTCG".to_owned(),
        "fenris" | "fenrisb" | "fenristest" | "fenris_beta" | "fenris_ptr" | "fen" => {
            "Fen".to_owned()
        }
        "osi" | "osit" | "osi_test" => "OSI".to_owned(),
        "d3" | "d3t" | "diablo3" | "diablo3_ptr" => "D3".to_owned(),
        "s2" | "s2t" | "s2_ptr" => "S2".to_owned(),
        "s1" | "s1t" | "s1_ptr" => "S1".to_owned(),
        "pro" | "prot" | "prometheus" | "prometheus_test" => "Pro".to_owned(),
        "hero" | "herot" | "heroes" | "heroes_ptr" => "Hero".to_owned(),
        "w3" => "W3".to_owned(),
        "w1r" => "W1R".to_owned(),
        "w2r" => "W2R".to_owned(),
        "war1" | "w1" => "W1".to_owned(),
        "w2bn" | "w2" => "W2BN".to_owned(),
        "gryphon" | "gry" => "GRY".to_owned(),
        "anbs" => "ANBS".to_owned(),
        "drtl" | "drtl2" | "d1" | "d1h" => "D1".to_owned(),
        "rtro" => "RTRO".to_owned(),
        "wlby" => "WLBY".to_owned(),
        "lazr" | "lazarus" => "LAZR".to_owned(),
        "viper" | "vipr" => "VIPR".to_owned(),
        "ark" => "ARK".to_owned(),
        _ => {
            if let Some(known) = lookup(key) {
                known
                    .launch_code
                    .split('_')
                    .next()
                    .unwrap_or(known.launch_code)
                    .to_owned()
            } else {
                key.to_ascii_uppercase()
            }
        }
    }
}

/// Map a BGS presence FourCC program code (e.g. `"WoW"`, `"Fen"`, `"WTCG"`) to
/// a human-readable game title. Returns `None` for non-game or unknown codes.
pub fn title_for_bgs_program(program: &str) -> Option<&'static str> {
    let key = program.trim();
    if key.is_empty() {
        return None;
    }
    match key {
        "WoW" => Some("World of Warcraft"),
        "Fen" => Some("Diablo IV"),
        "WTCG" => Some("Hearthstone"),
        "OSI" => Some("Diablo II: Resurrected"),
        "Pro" => Some("Overwatch 2"),
        "D3" => Some("Diablo III"),
        "S2" => Some("StarCraft II"),
        "S1" => Some("StarCraft: Remastered"),
        "W3" => Some("Warcraft III: Reforged"),
        "Hero" => Some("Heroes of the Storm"),
        "W1R" => Some("Warcraft I: Remastered"),
        "W2R" => Some("Warcraft II: Remastered"),
        "ANBS" => Some("Diablo Immortal"),
        "VIPR" => Some("Call of Duty: Black Ops 4"),
        "ODIN" => Some("Call of Duty: Modern Warfare"),
        "ZEUS" => Some("Call of Duty: Black Ops Cold War"),
        "LAZR" => Some("Call of Duty: Modern Warfare 2 Campaign Remastered"),
        "FORE" => Some("Call of Duty: Vanguard"),
        "AUKS" => Some("Call of Duty: Modern Warfare II"),
        "GRY" => Some("Warcraft Rumble"),
        "RTRO" => Some("Blizzard Arcade Collection"),
        "WLBY" => Some("Crash Bandicoot 4: It's About Time"),
        _ => COMPAT_TABLE
            .iter()
            .find(|p| p.launch_code.eq_ignore_ascii_case(key))
            .map(|p| p.title),
    }
}

/// Command-line arguments appended by the official Battle.net client when
/// launching `product_code` with an auto-login `WEB_TOKEN` in Launch Options.
pub fn autologin_args(product_code: &str) -> Vec<String> {
    let uid = install_uid(product_code);
    if bgs_program_code(product_code).eq_ignore_ascii_case("WoW") {
        vec!["-launcherlogin".to_owned(), "-uid".to_owned(), uid]
    } else {
        vec!["-uid".to_owned(), uid]
    }
}

/// Login region string stored in `Launch Options\<program>\REGION` for `product_code`.
///
/// Global-realm titles such as Diablo IV (`fenris`), Warcraft Rumble (`gryphon`),
/// and Warcraft I/II Remastered (`w1r`, `w2r`) expect `"GLOBAL"`; regional titles
/// use `"US"`, `"EU"`, or `"KR"`.
pub fn autologin_region(product_code: &str, region: crate::Region) -> &'static str {
    match product_code.trim().to_ascii_lowercase().as_str() {
        "fenris" | "fenrisb" | "fenristest" | "fenris_beta" | "fenris_ptr" | "gryphon" | "w1r"
        | "w2r" | "ark" => "GLOBAL",
        _ => region.catalog_login_region(),
    }
}

/// Canonical relative Windows executable path for well-known Battle.net products.
///
/// Used as a deterministic offline hint when adopting or importing an existing
/// installation on disk (especially shared World of Warcraft folders with
/// multiple flavors and helper launchers) before CDN `product_config` is
/// hydrated.
pub fn known_windows_executable(product_code: &str) -> Option<&'static str> {
    match product_code.trim().to_ascii_lowercase().as_str() {
        "wow" => Some("_retail_/Wow.exe"),
        "wow_classic" => Some("_classic_/WowClassic.exe"),
        "wow_classic_era" | "wow_anniversary" | "wow_classic_anniversary" => {
            Some("_classic_era_/WowClassic.exe")
        }
        "wowt" | "wow_ptr" => Some("_ptr_/WowT.exe"),
        "fenris" | "fenrisb" | "fenristest" => Some("Diablo IV.exe"),
        "osi" | "osit" => Some("D2R.exe"),
        "d3" | "d3t" | "diablo3" => Some("x64/Diablo III64.exe"),
        "hsb" | "hs_beta" | "wtcg" => Some("Hearthstone.exe"),
        "pro" | "prot" | "prometheus" => Some("_retail_/Overwatch.exe"),
        "s2" | "s2t" => Some("Support64/SC2Switcher_x64.exe"),
        "s1" | "s1t" => Some("x86_64/StarCraft.exe"),
        "w3" => Some("_retail_/x86_64/Warcraft III.exe"),
        "hero" | "herot" | "heroes" => Some("Support64/HeroesSwitcher_x64.exe"),
        "d2" => Some("Diablo II.exe"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ricochet_titles_are_blocked_on_linux() {
        for code in ["codhq", "auks", "fore", "zeus", "odin", "viper"] {
            assert!(is_linux_blocked(code), "{code} should be blocked on Linux");
            assert!(uses_ricochet(code), "{code} should report Ricochet");
        }
        for code in ["wow", "s2", "d3", "pro", "fenris", "osi", "hsb"] {
            assert!(!is_linux_blocked(code), "{code} should be allowed on Linux");
            assert!(!uses_ricochet(code));
        }
    }

    #[test]
    fn distinguishes_auto_login_from_in_game_login() {
        assert!(requires_auto_login("fenris"));
        assert!(requires_auto_login("osi"));
        assert!(requires_auto_login("hsb"));
        assert!(requires_auto_login("hs_beta"));
        assert!(!requires_auto_login("wow"));
        assert!(!requires_auto_login("s2"));
        assert!(!requires_auto_login("pro"));
    }

    #[test]
    fn reports_native_macos_support() {
        for code in ["wow", "wow_classic", "s2", "s1", "hsb", "d3", "w3", "hero"] {
            assert!(has_native_macos(code), "{code} should have native macOS");
        }
        for code in ["fenris", "osi", "pro", "codhq"] {
            assert!(!has_native_macos(code), "{code} is Windows-only");
        }
    }

    #[test]
    fn resolves_by_code_uid_or_launch_code() {
        assert_eq!(lookup("prometheus").map(|c| c.product_code), Some("pro"));
        assert_eq!(lookup("WTCG").map(|c| c.product_code), Some("hsb"));
        assert_eq!(launch_code("fenris"), Some("Fen"));
        assert_eq!(lookup("d2").map(|c| c.launch_code), Some("D2DV"));
        assert_eq!(lookup("d2lod").map(|c| c.launch_code), Some("D2XP"));
        assert!(!is_linux_blocked("d2"));
        assert!(!requires_auto_login("d2"));
        assert!(!has_native_macos("d2"));
        assert_eq!(install_uid("pro"), "prometheus");
        assert_eq!(install_uid("custom-demo"), "custom_demo");
        assert_eq!(product_for_program_code("WTCG"), "hsb");
        assert_eq!(product_for_program_code("Fen"), "fenris");
    }

    #[test]
    fn maps_bgs_program_codes_and_autologin_args() {
        assert_eq!(bgs_program_code("hsb"), "WTCG");
        assert_eq!(bgs_program_code("hs_beta"), "WTCG");
        assert_eq!(bgs_program_code("fenris"), "Fen");
        assert_eq!(bgs_program_code("osi"), "OSI");
        assert_eq!(bgs_program_code("wow"), "WoW");
        assert_eq!(bgs_program_code("wow_classic"), "WoW");
        assert_eq!(bgs_program_code("wow_anniversary"), "WoW");
        assert_eq!(bgs_program_code("w2r"), "W2R");
        assert_eq!(bgs_program_code("gryphon"), "GRY");

        assert_eq!(autologin_args("hsb"), vec!["-uid", "hs_beta"]);
        assert_eq!(autologin_args("fenris"), vec!["-uid", "fenris"]);
        assert_eq!(autologin_args("osi"), vec!["-uid", "osi"]);
        assert_eq!(autologin_args("lazr"), vec!["-uid", "lazarus"]);
        assert_eq!(autologin_args("wow"), vec!["-launcherlogin", "-uid", "wow"]);
        assert_eq!(
            autologin_args("wow_classic"),
            vec!["-launcherlogin", "-uid", "wow_classic"]
        );
        assert_eq!(
            autologin_args("wow_anniversary"),
            vec!["-launcherlogin", "-uid", "wow_classic_anniversary"]
        );

        assert_eq!(autologin_region("fenris", crate::Region::Us), "GLOBAL");
        assert_eq!(autologin_region("w2r", crate::Region::Eu), "GLOBAL");
        assert_eq!(autologin_region("hsb", crate::Region::Us), "US");
        assert_eq!(autologin_region("hsb", crate::Region::Eu), "EU");
        assert_eq!(autologin_region("hsb", crate::Region::Tw), "KR");
    }

    #[test]
    fn maps_bgs_program_codes_to_human_readable_titles() {
        let expected = [
            ("WoW", "World of Warcraft"),
            ("Fen", "Diablo IV"),
            ("WTCG", "Hearthstone"),
            ("OSI", "Diablo II: Resurrected"),
            ("Pro", "Overwatch 2"),
            ("D3", "Diablo III"),
            ("S2", "StarCraft II"),
            ("S1", "StarCraft: Remastered"),
            ("W3", "Warcraft III: Reforged"),
            ("Hero", "Heroes of the Storm"),
            ("W1R", "Warcraft I: Remastered"),
            ("W2R", "Warcraft II: Remastered"),
            ("ANBS", "Diablo Immortal"),
            ("VIPR", "Call of Duty: Black Ops 4"),
            ("ODIN", "Call of Duty: Modern Warfare"),
            ("ZEUS", "Call of Duty: Black Ops Cold War"),
            ("LAZR", "Call of Duty: Modern Warfare 2 Campaign Remastered"),
            ("FORE", "Call of Duty: Vanguard"),
            ("AUKS", "Call of Duty: Modern Warfare II"),
            ("GRY", "Warcraft Rumble"),
            ("RTRO", "Blizzard Arcade Collection"),
            ("WLBY", "Crash Bandicoot 4: It's About Time"),
        ];
        for (code, title) in expected {
            assert_eq!(title_for_bgs_program(code), Some(title), "code {code}");
        }
        assert_eq!(title_for_bgs_program("App"), None);
        assert_eq!(title_for_bgs_program("BSAp"), None);
        assert_eq!(title_for_bgs_program("UNKN"), None);
        assert_eq!(title_for_bgs_program(""), None);
    }

    #[test]
    fn resolves_known_windows_executables() {
        assert_eq!(known_windows_executable("wow"), Some("_retail_/Wow.exe"));
        assert_eq!(
            known_windows_executable("wow_classic"),
            Some("_classic_/WowClassic.exe")
        );
        assert_eq!(known_windows_executable("fenris"), Some("Diablo IV.exe"));
        assert_eq!(known_windows_executable("osi"), Some("D2R.exe"));
        assert_eq!(
            known_windows_executable("pro"),
            Some("_retail_/Overwatch.exe")
        );
        assert_eq!(known_windows_executable("unknown_game"), None);
    }
}
