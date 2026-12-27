//! Release asset classification and platform/architecture selection.

use serde::{Deserialize, Serialize};

use crate::catalog::BootKind;

/// Target operating system of a release asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    Linux,
    Windows,
    Mac,
}

impl Os {
    /// Catalog key used inside `CatalogEntry::assets` and `files`.
    pub fn catalog_key(self) -> &'static str {
        match self {
            Os::Linux => "linux",
            Os::Windows => "windows",
            Os::Mac => "macos",
        }
    }
}

/// CPU architecture of the target machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    X64,
    Arm64,
}

impl Arch {
    pub fn current() -> Self {
        if cfg!(target_arch = "aarch64") {
            Arch::Arm64
        } else {
            Arch::X64
        }
    }
}

/// Minimal metadata of a GitHub/Forgejo release asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
    /// Optional hex SHA-256 digest (e.g. from GitHub's `digest: "sha256:..."`).
    pub sha256: Option<String>,
}

/// Packaging format of a release asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    Zip,
    Tar,
    TarGz,
    TarXz,
    TarZst,
    TarBz2,
    SevenZ,
    Rar,
    AppImage,
    Dmg,
    PortableExe,
    WindowsInstaller,
    Flatpak,
    Unsupported,
}

/// Selected release asset together with its classified packaging kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickedAsset<'a> {
    pub asset: &'a ReleaseAsset,
    pub kind: AssetKind,
}

fn ends_with_ci(s: &str, suffix: &str) -> bool {
    s.len() >= suffix.len()
        && s.as_bytes()
            .get(s.len() - suffix.len()..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix.as_bytes()))
}

fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    !n.is_empty() && h.len() >= n.len() && h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

/// Classify a release file name into its packaging format.
pub fn classify_asset(name: &str, boot_kind: Option<BootKind>) -> AssetKind {
    if ends_with_ci(name, ".zip") {
        AssetKind::Zip
    } else if ends_with_ci(name, ".tar.gz") || ends_with_ci(name, ".tgz") {
        AssetKind::TarGz
    } else if ends_with_ci(name, ".tar.xz") || ends_with_ci(name, ".txz") {
        AssetKind::TarXz
    } else if ends_with_ci(name, ".tar.zst") || ends_with_ci(name, ".tzst") {
        AssetKind::TarZst
    } else if ends_with_ci(name, ".tar.bz2")
        || ends_with_ci(name, ".tbz2")
        || ends_with_ci(name, ".tbz")
    {
        AssetKind::TarBz2
    } else if ends_with_ci(name, ".tar") {
        AssetKind::Tar
    } else if ends_with_ci(name, ".7z") {
        AssetKind::SevenZ
    } else if ends_with_ci(name, ".rar") {
        AssetKind::Rar
    } else if ends_with_ci(name, ".appimage") {
        AssetKind::AppImage
    } else if ends_with_ci(name, ".dmg") {
        AssetKind::Dmg
    } else if ends_with_ci(name, ".flatpak") {
        AssetKind::Flatpak
    } else if ends_with_ci(name, ".msi") {
        AssetKind::WindowsInstaller
    } else if ends_with_ci(name, ".exe") {
        if boot_kind == Some(BootKind::Installer) || looks_like_installer(name) {
            AssetKind::WindowsInstaller
        } else {
            AssetKind::PortableExe
        }
    } else {
        AssetKind::Unsupported
    }
}

fn looks_like_installer(name: &str) -> bool {
    contains_ascii_ci(name, "setup") || contains_ascii_ci(name, "install")
}

/// Non-game sidecar files ignored during heuristic selection.
fn is_ignored_extra(low: &str) -> bool {
    const SUFFIXES: &[&str] = &[
        ".sha256",
        ".sha256sum",
        ".sha512",
        ".md5",
        ".sig",
        ".asc",
        ".zsync",
        ".pdb",
        ".txt",
        ".json",
        ".md",
    ];
    if SUFFIXES.iter().any(|s| low.ends_with(s)) {
        return true;
    }
    const TOKENS: &[&str] = &[
        "debug",
        "symbols",
        "source",
        "src",
        "server",
        "dedicated",
        "shader-translator",
        "pdbs",
    ];
    TOKENS.iter().any(|tok| contains_word(low, tok))
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = haystack.get(start..).and_then(|s| s.find(needle)) {
        let idx = start + pos;
        let before_ok = idx == 0 || !haystack.as_bytes()[idx - 1].is_ascii_alphanumeric();
        let end = idx + needle.len();
        let after_ok = end == haystack.len() || !haystack.as_bytes()[end].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Case-insensitive glob matching supporting `*` and `?` without heap allocations.
pub fn glob_matches(pattern: &str, text: &str) -> bool {
    let p = pattern.as_bytes();
    let t = text.as_bytes();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_p, mut star_t) = (None, 0usize);

    while let Some(&tb) = t.get(ti) {
        if let Some(&pb) = p.get(pi)
            && (pb == b'?' || pb.eq_ignore_ascii_case(&tb))
        {
            pi += 1;
            ti += 1;
        } else if p.get(pi) == Some(&b'*') {
            star_p = Some(pi);
            pi += 1;
            star_t = ti;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while p.get(pi) == Some(&b'*') {
        pi += 1;
    }
    pi == p.len()
}

/// Select the best release asset for `(os, arch)`.
///
/// When the catalog supplies an explicit glob `pattern` for `os`, matching
/// assets are tried first; otherwise a scored platform/architecture heuristic
/// picks the cleanest build.
pub fn pick_asset<'a>(
    assets: &'a [ReleaseAsset],
    pattern: Option<&str>,
    os: Os,
    arch: Arch,
    boot_kind: Option<BootKind>,
) -> Option<PickedAsset<'a>> {
    if let Some(pat) = pattern.map(str::trim).filter(|s| !s.is_empty()) {
        let mut best: Option<(i32, PickedAsset<'a>)> = None;
        for asset in assets {
            if !glob_matches(pat, &asset.name) {
                continue;
            }
            let kind = classify_asset(&asset.name, boot_kind);
            if kind == AssetKind::Unsupported {
                continue;
            }
            let score = arch_score(&asset.name, arch);
            if best.as_ref().is_none_or(|(s, _)| score > *s) {
                best = Some((score, PickedAsset { asset, kind }));
            }
        }
        if let Some((_, picked)) = best {
            return Some(picked);
        }
    }

    let mut best: Option<(i32, PickedAsset<'a>)> = None;
    for asset in assets {
        let kind = classify_asset(&asset.name, boot_kind);
        if kind == AssetKind::Unsupported {
            continue;
        }
        let low = asset.name.to_ascii_lowercase();
        if is_ignored_extra(&low) {
            continue;
        }
        let Some(score) = score_asset(&low, kind, os, arch) else {
            continue;
        };
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, PickedAsset { asset, kind }));
        }
    }
    best.map(|(_, picked)| picked)
}

fn arch_score(name: &str, arch: Arch) -> i32 {
    let low = name.to_ascii_lowercase();
    arch_score_lower(&low, arch)
}

fn arch_score_lower(low: &str, arch: Arch) -> i32 {
    let is_arm = contains_word(low, "arm64") || contains_word(low, "aarch64");
    let is_x64 = contains_word(low, "x64")
        || contains_word(low, "x86_64")
        || contains_word(low, "amd64")
        || contains_word(low, "win64");
    let is_universal = contains_word(low, "universal");
    match arch {
        Arch::X64 => {
            if is_arm && !is_universal {
                -50
            } else if is_x64 {
                20
            } else {
                0
            }
        }
        Arch::Arm64 => {
            if is_arm {
                25
            } else if is_universal {
                20
            } else if is_x64 {
                5
            } else {
                0
            }
        }
    }
}

fn score_asset(low: &str, kind: AssetKind, os: Os, arch: Arch) -> Option<i32> {
    let names_win = contains_word(low, "windows")
        || contains_word(low, "win64")
        || contains_word(low, "win32")
        || contains_word(low, "win");
    let names_linux = contains_word(low, "linux")
        || contains_word(low, "ubuntu")
        || contains_word(low, "steamos")
        || matches!(kind, AssetKind::AppImage | AssetKind::Flatpak);
    let names_mac = contains_word(low, "macos")
        || contains_word(low, "osx")
        || contains_word(low, "darwin")
        || contains_word(low, "mac")
        || kind == AssetKind::Dmg;

    let mut score = match os {
        Os::Linux => {
            if names_win
                || names_mac
                || matches!(
                    kind,
                    AssetKind::PortableExe | AssetKind::WindowsInstaller | AssetKind::Dmg
                )
            {
                return None;
            }
            let base = if names_linux { 40 } else { 0 };
            let fmt = match kind {
                AssetKind::TarGz
                | AssetKind::TarXz
                | AssetKind::TarZst
                | AssetKind::TarBz2
                | AssetKind::Tar => 25,
                AssetKind::AppImage => 22,
                AssetKind::Zip | AssetKind::SevenZ => 18,
                AssetKind::Flatpak => 5,
                AssetKind::Rar => 4,
                _ => return None,
            };
            if base == 0
                && !matches!(
                    kind,
                    AssetKind::AppImage | AssetKind::TarGz | AssetKind::TarXz | AssetKind::TarZst
                )
            {
                return None;
            }
            base + fmt
        }
        Os::Windows => {
            if names_linux
                || names_mac
                || matches!(
                    kind,
                    AssetKind::AppImage | AssetKind::Dmg | AssetKind::Flatpak
                )
            {
                return None;
            }
            let base = if names_win { 40 } else { 10 };
            let fmt = match kind {
                AssetKind::Zip => 25,
                AssetKind::SevenZ => 20,
                AssetKind::PortableExe => 16,
                AssetKind::WindowsInstaller => 10,
                AssetKind::Rar => 6,
                AssetKind::TarGz
                | AssetKind::TarXz
                | AssetKind::TarZst
                | AssetKind::TarBz2
                | AssetKind::Tar => 4,
                _ => return None,
            };
            base + fmt
        }
        Os::Mac => {
            if names_win
                || names_linux
                || matches!(
                    kind,
                    AssetKind::AppImage
                        | AssetKind::Flatpak
                        | AssetKind::PortableExe
                        | AssetKind::WindowsInstaller
                )
            {
                return None;
            }
            let base = if names_mac { 40 } else { return None };
            let fmt = match kind {
                AssetKind::Zip => 25,
                AssetKind::Dmg => 22,
                AssetKind::TarGz
                | AssetKind::TarXz
                | AssetKind::TarZst
                | AssetKind::TarBz2
                | AssetKind::Tar => 18,
                AssetKind::SevenZ => 12,
                AssetKind::Rar => 4,
                _ => return None,
            };
            base + fmt
        }
    };

    score += arch_score_lower(low, arch);
    Some(score)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> ReleaseAsset {
        ReleaseAsset {
            name: name.into(),
            download_url: format!("https://github.com/o/r/releases/download/v1/{name}"),
            size: 1024,
            sha256: None,
        }
    }

    #[test]
    fn glob_matching_is_case_insensitive() {
        assert!(glob_matches(
            "Zelda64Recompiled-*-Linux-X64.zip",
            "zelda64recompiled-v1.2.2-linux-x64.zip"
        ));
        assert!(!glob_matches(
            "Zelda64Recompiled-*-Linux-X64.zip",
            "Zelda64Recompiled-v1.2.2-Windows.zip"
        ));
    }

    #[test]
    fn picks_matching_os_and_skips_debug_and_checksums() {
        let list = vec![
            asset("Game-v1-Linux-x64-debug.tar.gz"),
            asset("Game-v1-Linux-x64.tar.gz.sha256"),
            asset("Game-v1-Linux-x64.AppImage"),
            asset("Game-v1-Windows-x64.zip"),
            asset("Game-v1-macOS-arm64.dmg"),
        ];

        let linux = pick_asset(&list, None, Os::Linux, Arch::X64, None).unwrap();
        assert_eq!(linux.asset.name, "Game-v1-Linux-x64.AppImage");
        assert_eq!(linux.kind, AssetKind::AppImage);

        let win = pick_asset(&list, None, Os::Windows, Arch::X64, None).unwrap();
        assert_eq!(win.asset.name, "Game-v1-Windows-x64.zip");
        assert_eq!(win.kind, AssetKind::Zip);

        let mac = pick_asset(&list, None, Os::Mac, Arch::Arm64, None).unwrap();
        assert_eq!(mac.asset.name, "Game-v1-macOS-arm64.dmg");
        assert_eq!(mac.kind, AssetKind::Dmg);
    }

    #[test]
    fn explicit_catalog_glob_wins_and_classifies_installer() {
        let list = vec![asset("MyPort-Setup.exe"), asset("MyPort-Source.zip")];
        let picked = pick_asset(
            &list,
            Some("MyPort-Setup.exe"),
            Os::Windows,
            Arch::X64,
            Some(BootKind::Installer),
        )
        .unwrap();
        assert_eq!(picked.kind, AssetKind::WindowsInstaller);
    }

    #[test]
    fn explicit_glob_tie_keeps_first_matching_asset() {
        let list = vec![
            asset("Port-Linux-arm64.zip"),
            asset("Port-Linux-x64-first.zip"),
            asset("Port-Linux-x64-second.zip"),
        ];
        let picked =
            pick_asset(&list, Some("Port-Linux-*.zip"), Os::Linux, Arch::X64, None).unwrap();
        assert_eq!(picked.asset.name, "Port-Linux-x64-first.zip");
    }
}
