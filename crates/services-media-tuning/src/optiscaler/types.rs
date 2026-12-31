//! Public status and install parameter types for [`crate::optiscaler`].

use std::path::{Path, PathBuf};

use irori_reshade::optiscaler::{
    self, OptiscalerChannel, OptiscalerConfig, OptiscalerRelease, ProxyDll,
};
use irori_reshade::{AgilitySdkInfo, Detection, Manifest, agility_proxy_conflict};
use irori_settings_schema::OptiscalerDefaults;

/// What the OptiScaler panel shows for one game.
#[derive(Debug, Clone, Default)]
pub struct OptiscalerStatus {
    /// The installed OptiScaler manifest, when installed.
    pub manifest: Option<Manifest>,
    /// The release channel checked for [`Self::latest`].
    pub channel: OptiscalerChannel,
    /// Latest release in [`Self::channel`], when GitHub or cache could be read.
    pub latest: Option<OptiscalerRelease>,
    /// Latest Apex Neural Rendering FG release, when ANR FG is installed and
    /// GitHub or cache could be read.
    pub latest_anr_fg: Option<OptiscalerRelease>,
    /// Why the release check failed, if it did.
    pub catalog_error: Option<String>,
    /// Unix time at which a GitHub rate limit on the release check expires.
    pub catalog_limited_until: Option<u64>,
    /// Auto-detected 64-bit game executable and target folder, when found.
    pub detected: Option<Detection>,
    /// Anticheat systems AreWeAntiCheatYet lists for the game (ask before
    /// installing).
    pub anticheat: Vec<String>,
    /// DirectX 12 Agility SDK detection result for the target executable/folder.
    pub agility_sdk: AgilitySdkInfo,
    /// Recommended non-`d3d12.dll` proxy DLL when Agility SDK is detected.
    pub safe_proxy: ProxyDll,
}

impl OptiscalerStatus {
    /// Whether the installed OptiScaler came from a user-imported local archive.
    pub fn is_local_archive(&self) -> bool {
        self.manifest
            .as_ref()
            .and_then(|m| m.source.as_ref())
            .is_some_and(|s| s.id == "local")
    }

    /// Whether the OptiScaler binary itself has a newer release in
    /// [`Self::channel`], or the selected channel differs from the installed
    /// channel. Always `false` for user-imported local archive builds.
    pub fn optiscaler_update_available(&self) -> bool {
        if self.is_local_archive() {
            return false;
        }
        let (Some(manifest), Some(latest)) = (&self.manifest, &self.latest) else {
            return false;
        };
        if !manifest.complete {
            return false;
        }
        if manifest
            .optiscaler
            .as_ref()
            .is_some_and(|cfg| cfg.channel != self.channel)
        {
            return true;
        }
        optiscaler::is_newer_release(self.channel, &manifest.version, &latest.version)
    }

    /// Whether an installed ANR FG companion has a newer release available.
    pub fn anr_fg_update_available(&self) -> bool {
        let (Some(manifest), Some(latest_anr)) = (&self.manifest, &self.latest_anr_fg) else {
            return false;
        };
        if !manifest.complete {
            return false;
        }
        manifest.optiscaler.as_ref().is_some_and(|cfg| {
            cfg.enable_anr_fg
                && optiscaler::is_newer_anr_fg_release(
                    cfg.anr_fg_version.as_deref(),
                    &latest_anr.version,
                )
        })
    }

    /// Whether a newer release of OptiScaler or its enabled ANR FG companion is
    /// available, or the selected channel differs from the installed channel.
    pub fn update_available(&self) -> bool {
        self.optiscaler_update_available() || self.anr_fg_update_available()
    }

    /// Whether `proxy` conflicts with a detected DX12 Agility SDK installation.
    pub fn agility_conflict(&self, proxy: ProxyDll) -> bool {
        agility_proxy_conflict(&self.agility_sdk, proxy)
    }

    /// Persisted OptiScaler options of the installed manifest, if present.
    pub fn installed_config(&self) -> Option<&OptiscalerConfig> {
        self.manifest.as_ref()?.optiscaler.as_ref()
    }

    /// Game executable OptiScaler is installed beside, or the auto-detected one.
    pub fn target_exe(&self) -> Option<&Path> {
        self.manifest
            .as_ref()
            .map(|m| m.exe.as_path())
            .or_else(|| self.detected.as_ref().map(|d| d.exe.as_path()))
    }

    /// Game directory OptiScaler is installed in, or the auto-detected one.
    pub fn target_dir(&self) -> Option<&Path> {
        self.manifest
            .as_ref()
            .map(|m| m.dir.as_path())
            .or_else(|| self.detected.as_ref().map(|d| d.dir.as_path()))
    }
}

/// Parameters for installing or updating OptiScaler for one game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OptiscalerInstallParams {
    /// OptiScaler options (channel, GPU driver mode, proxy DLL, OptiPatcher).
    pub config: OptiscalerConfig,
    /// Explicit executable chosen by the user, overriding auto-detection.
    pub chosen_exe: Option<PathBuf>,
    /// Explicitly confirmed by the user to overwrite an unmanaged file already
    /// occupying the target proxy slot.
    pub overwrite_proxy: bool,
    /// Optional user-selected local `.7z` / `.zip` OptiScaler build archive.
    /// When set, installation is 100% offline with zero GitHub requests.
    pub local_archive: Option<PathBuf>,
}

impl OptiscalerInstallParams {
    /// Build install parameters honoring the game's configured OptiScaler
    /// defaults (including `Stable` vs `Nightly` channel, proxy DLL, GPU mode,
    /// and upscaler preferences).
    pub fn from_defaults(defaults: &OptiscalerDefaults, overwrite_proxy: bool) -> Self {
        Self {
            config: OptiscalerConfig::from_defaults(defaults),
            chosen_exe: None,
            overwrite_proxy,
            local_archive: None,
        }
    }
}
