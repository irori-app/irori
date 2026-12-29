//! A passive window root keeps component tests independent of catalog services.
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
        for prefix in [
            "game.",
            "addons.",
            "settings.",
            "manage.",
            "shell.",
            "bigpicture.",
        ] {
            irori_ui::i18n::register(irori_ui::i18n::WORKSPACE_CATALOGS.scoped(prefix));
        }
    });
}
