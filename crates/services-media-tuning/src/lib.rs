//! RTSS, Sunshine, OptiScaler, ReShade, RenoDX, vkBasalt shader packs, hex
//! patches, and replay capture service extensions for [`irori_services::Backend`].

#![forbid(unsafe_code)]

use std::ops::Deref;
use std::sync::Arc;

use irori_services::Backend;

pub use irori_services::animated_art;
pub mod dlss;
mod ext;
mod frame_gen_updates;
pub mod hex_patch;
mod hooks;
pub use irori_services::logo_art;
pub mod optiscaler;
pub mod overlay;
pub mod renodx;
pub mod replay;
pub mod reshade;
pub mod rtss;
pub mod sound_pack;
#[cfg(feature = "steam-controller")]
pub mod steam_controller;
pub mod sunshine;
#[cfg(all(test, unix))]
mod tests;
pub mod tuning_controller;
pub mod vkbasalt_packs;

pub use dlss::{DlssGameStatus, ScannedGameDll};
pub use ext::MediaTuningServiceExt;
pub use hooks::register;
pub use irori_framegen as frame_gen_install;
pub use irori_platform::process_util::spawn_vkcube_preview;
pub use irori_reshade::{
    DlssLibraryEntry, DlssLibraryIndex, DlssSlotSelection, ExistingDllKind, GameNgxSlot, NgxDllKind,
};
pub use optiscaler::{OptiscalerInstallParams, OptiscalerStatus};
pub use renodx::{RenodxChoice, RenodxDetectedEngine, RenodxMatchKind, RenodxStatus};
pub use replay::{QuickLaunchShortcut, Recorder, RecorderInfo, ReplayInfo, ShortcutState};
pub use reshade::{ReshadeStatus, reshade_needs_steam_overrides, supports_reshade};
pub use sound_pack::{
    SoundCacheTarget, ensure_scaled_wav_cache, flush_all_installed_scaled_caches,
    flush_scaled_sound_cache, invalidate_sound_pack_cache, read_bounded_sound_file,
    register_sound_pack_invalidate_hook, resolve_pack_sound_dir, resolve_sound_pack_cue,
    scale_pcm_wav_bytes,
};
pub use sunshine::{
    StreamClient, StreamHost, SunshineInstall, SunshineLogin, SunshineReport, SunshineStatus,
};
pub use vkbasalt_packs::{
    SHADER_PACKS, ShaderPackId, ShaderPackSpec, VkBasaltAvailability, VkBasaltStatus,
};

/// Owned thin wrapper around [`Backend`] enabling inherent `impl Svc` blocks
/// across submodules without violating Rust's orphan rule.
#[derive(Clone)]
pub(crate) struct Svc(pub(crate) Backend);

impl Deref for Svc {
    type Target = Backend;
    fn deref(&self) -> &Backend {
        &self.0
    }
}

impl Svc {
    pub(crate) fn rtss(&self) -> Arc<rtss::RtssService> {
        self.get_or_init_extension(rtss::RtssService::new)
    }

    pub(crate) fn sunshine(&self) -> Arc<sunshine::SunshineService> {
        self.get_or_init_extension(sunshine::SunshineService::default)
    }

    pub(crate) fn replay_state(&self) -> Arc<replay::ReplayState> {
        self.get_or_init_extension(replay::ReplayState::default)
    }

    #[cfg(feature = "steam-controller")]
    pub(crate) fn steam_controller(&self) -> Arc<steam_controller::SteamControllerService> {
        self.get_or_init_extension(steam_controller::SteamControllerService::new)
    }
}
