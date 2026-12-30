//! Implementations of `irori_ui::store_ports::*` wired to concrete stores.

macro_rules! wire_ports {
    ($($(#[$c:meta])? $m:ident => ($cell:ident, $set:ident, $get:ident, $e:ident);)*) => {
        $($(#[$c])? mod $m;)*
        /// Install every compiled store port into `irori_ui::store_ports`.
        pub fn install(cx: &mut gpui_kit::App) {
            $($(#[$c])? if let Some(s) = crate::stores::$cell.get() { irori_ui::store_ports::$set(Some($m::new(s.$e())), cx); })*
            irori_ui::store_ports::install_extensions_port(
                Some(std::sync::Arc::new(crate::stores::build_extension_store)),
                cx,
            );
        }
        #[cfg(test)] fn assert_all_none(cx: &gpui_kit::App) { $(assert!(irori_ui::store_ports::$get(cx).is_none());)* }
    };
}

wire_ports! {
    #[cfg(feature = "store-battlenet")] battlenet => (BATTLENET, install_battlenet_port, battlenet_port, clone);
    #[cfg(feature = "store-epic")] epic => (EPIC, install_epic_port, epic_port, main);
    #[cfg(feature = "store-gog")] gog => (GOG, install_gog_port, gog_port, clone);
    #[cfg(feature = "store-launchers")] launchers => (LAUNCHERS, install_launchers_port, launchers_port, clone);
    #[cfg(feature = "store-steam")] steam => (STEAM, install_steam_port, steam_port, clone);
    #[cfg(feature = "store-recomp")] recomp => (RECOMP, install_recomp_port, recomp_port, clone);
    #[cfg(feature = "store-emulation")] emulation => (EMULATION, install_emulation_port, emulation_port, clone);
    sideload => (SIDELOAD, install_sideload_port, sideload_port, clone);
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::EventBus;
    use irori_settings_schema::AppSettings;
    use irori_sideload::SideloadStore;
    use irori_ui::store_ports as sp;

    #[cfg(feature = "store-epic")]
    pub(in crate::store_ports) fn ensure_test_paths() -> &'static std::path::Path {
        static ROOT: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
        ROOT.get_or_init(|| {
            let tmp = tempfile::tempdir().expect("temp test paths dir");
            let _ = irori_core::Paths::init(irori_core::Paths::under(tmp.path()));
            tmp
        })
        .path()
    }

    #[gpui_kit::test]
    fn ports_default_to_none_and_can_be_installed_and_cleared(cx: &mut gpui_kit::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let cfg = std::sync::Arc::new(|| std::sync::Arc::new(AppSettings::default()));
        let s = SideloadStore::with_config_dir(EventBus::new(), cfg, dir.path().join("s"));
        cx.update(|cx| {
            assert_all_none(cx);
            sp::install_sideload_port(Some(sideload::new(s)), cx);
            assert!(sp::sideload_port(cx).is_some());
            sp::install_sideload_port(None, cx);
            assert!(sp::sideload_port(cx).is_none());
        });
    }
}
