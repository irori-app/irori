//! Uniform feature and store registration and volatile cache eviction hooks
//! for the desktop shell.
//!
//! Centralizes compile-time `#[cfg(feature = "...")]` wiring so `main.rs` and
//! `pages.rs` stay free of duplicated feature-gate boilerplate while keeping
//! startup order and `--no-default-features` compilation identical.

use gpui_kit::App;

/// Descriptor for a compiled feature bundle registered at shell startup.
pub(crate) struct FeaturePlugin {
    pub(crate) init: fn(&mut App),
}

/// All compiled feature bundles in startup initialization order.
const FEATURE_PLUGINS: &[FeaturePlugin] = &[
    FeaturePlugin {
        init: irori_bp_overlay::init,
    },
    #[cfg(feature = "feature-bp-tuning")]
    FeaturePlugin {
        init: irori_bp_tuning::init,
    },
    #[cfg(feature = "feature-bp-store")]
    FeaturePlugin {
        init: irori_bp_store::init,
    },
    FeaturePlugin {
        init: irori_bigpicture::init,
    },
    FeaturePlugin {
        init: irori_library::init,
    },
    FeaturePlugin {
        init: irori_import_dialogs::init,
    },
    FeaturePlugin {
        init: |cx| irori_ui::import_dialogs::install(crate::stores::import_dialog_hooks(), cx),
    },
    #[cfg(feature = "feature-stats")]
    FeaturePlugin {
        init: |_| irori_stats::init(),
    },
    FeaturePlugin {
        init: irori_manage::init,
    },
    FeaturePlugin {
        init: irori_downloads::init,
    },
    FeaturePlugin {
        init: irori_onboarding::init,
    },
    #[cfg(feature = "feature-mods")]
    FeaturePlugin {
        init: irori_feature_mods::init,
    },
    #[cfg(feature = "feature-discover")]
    FeaturePlugin {
        init: irori_discover::init,
    },
    #[cfg(feature = "feature-emulators")]
    FeaturePlugin {
        init: irori_emulators::init,
    },
    #[cfg(feature = "feature-wine")]
    FeaturePlugin {
        init: irori_wine::init,
    },
    FeaturePlugin {
        init: |_| irori_backups_ui::init(),
    },
    FeaturePlugin {
        init: irori_settings::init,
    },
    #[cfg(feature = "feature-extensions")]
    FeaturePlugin {
        init: |cx| {
            irori_extensions_ui::init(cx);
            cx.set_global(irori_extensions_ui::StudioReclaim(
                crate::tray_hide::schedule_art_burst_reclaim,
            ));
        },
    },
    #[cfg(feature = "feature-hud")]
    FeaturePlugin {
        init: irori_hud::init,
    },
    #[cfg(feature = "feature-graphics-tuning")]
    FeaturePlugin {
        init: irori_graphics_tuning::init,
    },
    #[cfg(feature = "feature-controller")]
    FeaturePlugin {
        init: irori_controller::init,
    },
    FeaturePlugin {
        init: irori_game::init,
    },
];

/// Initialize shared dialog hooks and every compiled feature plugin in
/// deterministic startup order.
pub(crate) fn init_features(cx: &mut App) {
    irori_ui_dialogs::init(cx);
    for plugin in FEATURE_PLUGINS {
        (plugin.init)(cx);
    }
}

/// Install store ports and concrete feature-specific store bridges.
pub(crate) fn install_feature_store_handles(cx: &mut App) {
    crate::store_ports::install(cx);
    #[cfg(all(target_os = "linux", feature = "store-xbox"))]
    if let Some(xbox) = crate::stores::XBOX.get() {
        irori_manage::install_xbox_store(crate::stores::xbox_account_store(xbox.clone()), cx);
    }
    #[cfg(feature = "store-emulation")]
    if let Some(emulation) = crate::stores::EMULATION.get() {
        irori_settings::install_emulation_store(
            crate::stores::launchbox_store(emulation.clone()),
            cx,
        );
    }
}

/// Whether an optional emulator engine install/uninstall operation is running.
#[cfg(feature = "feature-emulators")]
pub(crate) fn has_active_engine_ops(cx: &App) -> bool {
    irori_emulators::has_active_engine_ops(cx)
}

#[cfg(not(feature = "feature-emulators"))]
pub(crate) fn has_active_engine_ops(_cx: &App) -> bool {
    false
}

/// Clear optional Steam and anticheat detail caches.
pub(crate) fn clear_steam_and_anticheat() {
    #[cfg(feature = "store-steam")]
    if let Some(steam) = crate::stores::STEAM.get() {
        steam.clear_details_cache();
    }
    irori_extras::anticheat::clear_cache();
}

/// Clear optional Recomp catalog cache.
pub(crate) fn clear_recomp_cache() {
    #[cfg(feature = "store-recomp")]
    if let Some(recomp) = crate::stores::RECOMP.get() {
        recomp.clear_catalog_cache();
    }
}

/// Clear optional feature caches (deals and extension caches).
#[cfg(any(feature = "feature-discover", feature = "feature-extensions"))]
pub(crate) fn clear_optional_feature_caches(cx: &mut App, full_background: bool) {
    #[cfg(feature = "feature-discover")]
    irori_discover::clear_deals_cache(cx);
    #[cfg(feature = "feature-extensions")]
    if full_background {
        irori_extensions_ui::clear_volatile_caches(cx);
    } else {
        irori_extensions_ui::trial_bar::clear_idle_catalog_cache(cx);
    }
    #[cfg(not(feature = "feature-extensions"))]
    let _unused = full_background;
}

#[cfg(not(any(feature = "feature-discover", feature = "feature-extensions")))]
pub(crate) fn clear_optional_feature_caches(_cx: &mut App, _full_background: bool) {}
