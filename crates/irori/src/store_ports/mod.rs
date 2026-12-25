//! Implementations of `irori_ui::store_ports::*` wired to concrete stores
//! compiled into the `irori` binary.

#[cfg(feature = "store-emulation")]
mod emulation;
#[cfg(feature = "store-epic")]
mod epic;
#[cfg(feature = "store-gog")]
mod gog;
#[cfg(feature = "store-launchers")]
mod launchers;
#[cfg(feature = "store-recomp")]
mod recomp;
mod sideload;
#[cfg(feature = "store-steam")]
mod steam;

use gpui_kit::App;

/// Install every compiled store port into `irori_ui::store_ports`.
pub fn install(cx: &mut App) {
    #[cfg(feature = "store-epic")]
    if let Some(store) = crate::stores::EPIC.get() {
        irori_ui::store_ports::install_epic_port(Some(epic::new(store.main())), cx);
    }
    #[cfg(feature = "store-gog")]
    if let Some(store) = crate::stores::GOG.get() {
        irori_ui::store_ports::install_gog_port(Some(gog::new(store.clone())), cx);
    }
    #[cfg(feature = "store-launchers")]
    if let Some(store) = crate::stores::LAUNCHERS.get() {
        irori_ui::store_ports::install_launchers_port(Some(launchers::new(store.clone())), cx);
    }
    #[cfg(feature = "store-steam")]
    if let Some(store) = crate::stores::STEAM.get() {
        irori_ui::store_ports::install_steam_port(Some(steam::new(store.clone())), cx);
    }
    #[cfg(feature = "store-recomp")]
    if let Some(store) = crate::stores::RECOMP.get() {
        irori_ui::store_ports::install_recomp_port(Some(recomp::new(store.clone())), cx);
    }
    #[cfg(feature = "store-emulation")]
    if let Some(store) = crate::stores::EMULATION.get() {
        irori_ui::store_ports::install_emulation_port(Some(emulation::new(store.clone())), cx);
    }
    if let Some(store) = crate::stores::SIDELOAD.get() {
        irori_ui::store_ports::install_sideload_port(Some(sideload::new(store.clone())), cx);
    }
    irori_ui::store_ports::install_extensions_port(
        Some(std::sync::Arc::new(crate::stores::build_extension_store)),
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::TestAppContext;

    #[cfg(feature = "store-epic")]
    pub(in crate::store_ports) fn ensure_test_paths() -> &'static std::path::Path {
        use std::sync::OnceLock;
        static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
        let dir = ROOT.get_or_init(|| {
            let tmp = tempfile::tempdir().expect("create temp test paths dir");
            let _ = irori_core::Paths::init(irori_core::Paths::under(tmp.path()));
            tmp
        });
        dir.path()
    }

    #[gpui_kit::test]
    fn ports_default_to_none_and_can_be_installed_and_cleared(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let sideload_store = irori_sideload::SideloadStore::with_config_dir(
            irori_core::EventBus::new(),
            std::sync::Arc::new(|| std::sync::Arc::new(irori_core::AppSettings::default())),
            dir.path().join("sideload"),
        );
        cx.update(|cx| {
            assert!(irori_ui::store_ports::epic_port(cx).is_none());
            assert!(irori_ui::store_ports::gog_port(cx).is_none());
            assert!(irori_ui::store_ports::launchers_port(cx).is_none());
            assert!(irori_ui::store_ports::steam_port(cx).is_none());
            assert!(irori_ui::store_ports::recomp_port(cx).is_none());
            assert!(irori_ui::store_ports::emulation_port(cx).is_none());
            assert!(irori_ui::store_ports::sideload_port(cx).is_none());

            irori_ui::store_ports::install_sideload_port(
                Some(sideload::new(sideload_store.clone())),
                cx,
            );
            assert!(irori_ui::store_ports::sideload_port(cx).is_some());

            irori_ui::store_ports::install_sideload_port(None, cx);
            assert!(irori_ui::store_ports::sideload_port(cx).is_none());
        });
    }
}
