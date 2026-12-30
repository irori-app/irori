//! Unified detection and manual-folder identification for external desktop
//! game launchers (Heroic, Lutris, Faugus Launcher, Bottles, Playnite).
//!
//! Every screen (Onboarding, Getting started, empty library, Accounts/Stores)
//! queries this module off the UI thread so detection never diverges between
//! UI surfaces and the actual importers.

use std::path::{Path, PathBuf};

use irori_settings_schema::LauncherPaths;

/// An external desktop game launcher Irori can import from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExternalLauncherKind {
    Heroic,
    Lutris,
    Faugus,
    Bottles,
    Playnite,
    Scummvm,
}

impl ExternalLauncherKind {
    /// External launchers relevant to the current operating system, in display
    /// order.
    pub fn platform_all() -> &'static [ExternalLauncherKind] {
        #[cfg(target_os = "linux")]
        {
            &[
                ExternalLauncherKind::Heroic,
                ExternalLauncherKind::Lutris,
                ExternalLauncherKind::Faugus,
                ExternalLauncherKind::Bottles,
                ExternalLauncherKind::Scummvm,
            ]
        }
        #[cfg(target_os = "windows")]
        {
            &[
                ExternalLauncherKind::Heroic,
                ExternalLauncherKind::Playnite,
                ExternalLauncherKind::Scummvm,
            ]
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            &[ExternalLauncherKind::Heroic, ExternalLauncherKind::Scummvm]
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            ExternalLauncherKind::Heroic => "heroic",
            ExternalLauncherKind::Lutris => "lutris",
            ExternalLauncherKind::Faugus => "faugus",
            ExternalLauncherKind::Bottles => "bottles",
            ExternalLauncherKind::Playnite => "playnite",
            ExternalLauncherKind::Scummvm => "scummvm",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            ExternalLauncherKind::Heroic => "Heroic Games Launcher",
            ExternalLauncherKind::Lutris => "Lutris",
            ExternalLauncherKind::Faugus => "Faugus Launcher",
            ExternalLauncherKind::Bottles => "Bottles",
            ExternalLauncherKind::Playnite => "Playnite",
            ExternalLauncherKind::Scummvm => "ScummVM",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            ExternalLauncherKind::Heroic => "Heroic",
            ExternalLauncherKind::Lutris => "Lutris",
            ExternalLauncherKind::Faugus => "Faugus",
            ExternalLauncherKind::Bottles => "Bottles",
            ExternalLauncherKind::Playnite => "Playnite",
            ExternalLauncherKind::Scummvm => "ScummVM",
        }
    }
}

/// Result of probing one external launcher on disk (computed off the UI
/// thread).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LauncherProbe {
    pub detected: bool,
    pub path: Option<PathBuf>,
    /// True when `path` comes from a user-selected override in `LauncherPaths`.
    pub is_custom: bool,
}

/// Probe one external launcher, preferring its user-configured custom path in
/// `paths` when non-empty. Call off the UI thread.
pub fn probe_launcher(kind: ExternalLauncherKind, paths: &LauncherPaths) -> LauncherProbe {
    let custom = paths.for_id(kind.id());
    if let Some(custom_path) = custom.as_deref() {
        let resolved = validate_custom_path(kind, custom_path);
        return LauncherProbe {
            detected: resolved.is_some(),
            path: resolved.or_else(|| Some(custom_path.to_path_buf())),
            is_custom: true,
        };
    }
    let path = match kind {
        ExternalLauncherKind::Heroic => irori_core::paths::heroic_config_dir(),
        ExternalLauncherKind::Lutris => crate::lutris_import::LutrisDirs::discover()
            .into_iter()
            .next()
            .map(|d| d.data_dir),
        ExternalLauncherKind::Faugus => crate::wine_launchers::faugus::discover()
            .into_iter()
            .next()
            .and_then(|p| p.parent().map(Path::to_path_buf)),
        ExternalLauncherKind::Bottles => crate::wine_launchers::bottles::BottlesDirs::discover()
            .into_iter()
            .next()
            .map(|d| d.bottles_dir),
        ExternalLauncherKind::Playnite => {
            crate::playnite::PlayniteDirs::discover().map(|d| d.library_dir)
        }
        ExternalLauncherKind::Scummvm => crate::scummvm_import::discover_configs()
            .into_iter()
            .next()
            .and_then(|c| c.path.parent().map(Path::to_path_buf)),
    };
    LauncherProbe {
        detected: path.is_some(),
        path,
        is_custom: false,
    }
}

/// Probe every platform-relevant external launcher off the UI thread.
pub fn probe_all(paths: &LauncherPaths) -> Vec<(ExternalLauncherKind, LauncherProbe)> {
    ExternalLauncherKind::platform_all()
        .iter()
        .map(|&kind| (kind, probe_launcher(kind, paths)))
        .collect()
}

/// Validate a user-selected folder or file for a specific launcher, returning
/// the canonical data folder that should be displayed and persisted.
pub fn validate_custom_path(kind: ExternalLauncherKind, path: &Path) -> Option<PathBuf> {
    match kind {
        ExternalLauncherKind::Heroic => irori_core::paths::resolve_heroic_custom(path),
        ExternalLauncherKind::Lutris => {
            crate::lutris_import::LutrisDirs::from_custom(path).map(|d| d.data_dir)
        }
        ExternalLauncherKind::Faugus => crate::wine_launchers::faugus::resolve_custom(path)
            .and_then(|file| file.parent().map(Path::to_path_buf)),
        ExternalLauncherKind::Bottles => {
            crate::wine_launchers::bottles::BottlesDirs::from_custom(path).map(|d| d.bottles_dir)
        }
        ExternalLauncherKind::Playnite => {
            let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
            crate::playnite::PlayniteDirs::from_custom(path, appdata.as_deref())
                .map(|d| d.library_dir)
        }
        ExternalLauncherKind::Scummvm => crate::scummvm_import::resolve_custom(path)
            .and_then(|file| file.parent().map(Path::to_path_buf)),
    }
}

/// Inspect a user-selected folder and automatically identify which external
/// launcher (among the current platform's supported launchers) lives there.
pub fn identify_folder(path: &Path) -> Option<(ExternalLauncherKind, PathBuf)> {
    identify_folder_among(path, ExternalLauncherKind::platform_all())
}

/// Inspect `path` against an explicit list of launcher kinds (deterministic
/// testing across platforms).
pub fn identify_folder_among(
    path: &Path,
    candidates: &[ExternalLauncherKind],
) -> Option<(ExternalLauncherKind, PathBuf)> {
    for &kind in candidates {
        if let Some(resolved) = validate_custom_path(kind, path) {
            return Some((kind, resolved));
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "unit test helper or assertion")]
mod tests {
    use super::*;

    const ALL: [ExternalLauncherKind; 6] = [
        ExternalLauncherKind::Heroic,
        ExternalLauncherKind::Lutris,
        ExternalLauncherKind::Faugus,
        ExternalLauncherKind::Bottles,
        ExternalLauncherKind::Playnite,
        ExternalLauncherKind::Scummvm,
    ];

    #[test]
    fn identifies_each_launcher_folder_and_rejects_unknown_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        let empty = root.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(identify_folder_among(&empty, &ALL), None);

        let heroic = root.join("heroic");
        std::fs::create_dir_all(&heroic).unwrap();
        std::fs::write(heroic.join("config.json"), br#"{"defaultSettings":{}}"#).unwrap();
        assert_eq!(
            identify_folder_among(&heroic, &ALL),
            Some((ExternalLauncherKind::Heroic, heroic))
        );

        let lutris = root.join("lutris");
        std::fs::create_dir_all(&lutris).unwrap();
        std::fs::write(lutris.join("pga.db"), b"").unwrap();
        assert_eq!(
            identify_folder_among(&lutris, &ALL),
            Some((ExternalLauncherKind::Lutris, lutris))
        );

        let faugus = root.join("faugus-custom");
        std::fs::create_dir_all(&faugus).unwrap();
        std::fs::write(faugus.join("games.json"), b"[]").unwrap();
        assert_eq!(
            identify_folder_among(&faugus, &ALL),
            Some((ExternalLauncherKind::Faugus, faugus))
        );

        let bottles = root.join("bottles-custom");
        let one_bottle = bottles.join("Gaming");
        std::fs::create_dir_all(&one_bottle).unwrap();
        std::fs::write(one_bottle.join("bottle.yml"), b"Name: Gaming\n").unwrap();
        assert_eq!(
            identify_folder_among(&bottles, &ALL),
            Some((ExternalLauncherKind::Bottles, bottles))
        );

        let playnite = root.join("PlaynitePortable");
        let pn_lib = playnite.join("library");
        std::fs::create_dir_all(&pn_lib).unwrap();
        std::fs::write(pn_lib.join("games.db"), b"").unwrap();
        assert_eq!(
            identify_folder_among(&playnite, &ALL),
            Some((ExternalLauncherKind::Playnite, pn_lib))
        );

        let scummvm = root.join("scummvm-custom");
        std::fs::create_dir_all(&scummvm).unwrap();
        std::fs::write(scummvm.join("scummvm.ini"), b"[scummvm]\n").unwrap();
        assert_eq!(
            identify_folder_among(&scummvm, &ALL),
            Some((ExternalLauncherKind::Scummvm, scummvm))
        );
    }

    #[test]
    fn custom_path_in_launcher_paths_overrides_probe() {
        let tmp = tempfile::tempdir().unwrap();
        let faugus_dir = tmp.path().join("disk2/faugus-launcher");
        std::fs::create_dir_all(&faugus_dir).unwrap();
        std::fs::write(faugus_dir.join("games.json"), b"[]").unwrap();

        let paths = LauncherPaths {
            faugus: faugus_dir.to_string_lossy().into_owned(),
            ..Default::default()
        };
        let probe = probe_launcher(ExternalLauncherKind::Faugus, &paths);
        assert!(probe.detected);
        assert!(probe.is_custom);
        assert_eq!(probe.path, Some(faugus_dir));

        let broken = LauncherPaths {
            faugus: tmp
                .path()
                .join("nonexistent")
                .to_string_lossy()
                .into_owned(),
            ..Default::default()
        };
        let missing = probe_launcher(ExternalLauncherKind::Faugus, &broken);
        assert!(!missing.detected);
        assert!(missing.is_custom);
    }
}
