//! Big Picture in-game overlay, global hotkeys, controller input router, hold
//! hint, and 5-tab Quick Access drawer (`irori-bp-overlay`).
//!
//! Isolates the OS FFI overlay hotkeys (`RegisterHotKey`, Carbon global
//! hotkeys) and Win32 foreground/fullscreen queries (`SHQueryUserNotificationState`,
//! `AllowSetForegroundWindow`) out of `irori-bigpicture` core.

pub mod desktop_apps;
pub mod gamepad;
mod i18n;
pub mod overlay;
pub mod quick_access;

use gpui_kit::App;

pub use i18n::CATALOGS;

/// Register translations, controller routing, in-game overlay hotkeys, and the
/// Quick Access drawer hook factory with `irori-ui-bigpicture`.
pub fn init(cx: &mut App) {
    i18n::register();
    gamepad::install(cx);
    overlay::install(cx);
    quick_access::install_hooks(cx);
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::{Arc, OnceLock};

    use irori_core::Paths;
    use irori_services::Backend;
    use irori_settings_schema::DynStore;

    pub(crate) fn start_backend() -> Backend {
        static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
        let _ = ROOT.get_or_init(|| {
            let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("tempdir: {e:#}"));
            Paths::init(Paths::under(dir.path()));
            dir
        });
        Backend::start_for_tests(|_, _| Vec::<DynStore>::new())
            .unwrap_or_else(|e| panic!("backend starts: {e:#}"))
    }

    pub(crate) fn _keep_arc_used() -> Arc<()> {
        Arc::new(())
    }
}
