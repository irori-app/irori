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
