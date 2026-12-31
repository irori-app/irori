//! Passive GPUI test host and deterministic temp-path setup for Studio tests.
use gpui_kit::{App, Context, IntoElement, Render, Window, div};

pub(crate) struct SceneHost;
impl Render for SceneHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub(crate) fn ensure_test_paths() {
    static ROOT: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let _ = irori_core::Paths::init(irori_core::Paths::under(dir.path()));
        dir
    });
}

pub(crate) fn init(_cx: &mut App) {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        crate::i18n::register();
        use crate::host::i18n::{Catalogs, register};
        register(Catalogs::json(&[(
            "en",
            include_bytes!("../../feature-extensions/locales/en.json"),
        )]));
    });
}
