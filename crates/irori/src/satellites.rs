//! Optional service satellite registration and thin feature-gated wrappers.

use irori_services::Backend;

/// Register the enabled service satellite crates on `backend`.
pub(crate) fn register_service_satellites(_backend: &Backend) {
    #[cfg(feature = "services-backups")]
    irori_services_backups::register(_backend);
    #[cfg(feature = "services-mods")]
    irori_services_mods::register(_backend);
    #[cfg(feature = "services-discover")]
    irori_services_discover::register(_backend);
    #[cfg(feature = "services-media-tuning")]
    irori_services_media_tuning::register(_backend);
    #[cfg(feature = "services-prefixes")]
    irori_services_prefixes::register(_backend);
}

pub(crate) fn save_clip(_backend: &Backend) {
    #[cfg(feature = "services-media-tuning")]
    {
        use irori_services_media_tuning::MediaTuningServiceExt as _;
        _backend.save_clip();
    }
}

pub(crate) fn active_replay_title(_backend: &Backend) -> Option<String> {
    #[cfg(feature = "services-media-tuning")]
    {
        use irori_services_media_tuning::MediaTuningServiceExt as _;
        _backend.replay().map(|r| r.title)
    }
    #[cfg(not(feature = "services-media-tuning"))]
    None
}
