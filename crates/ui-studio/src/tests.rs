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
        let _ = crate::host::Paths::init(crate::host::Paths::under(dir.path()));
        dir
    });
}

pub(crate) fn init(_cx: &mut App) {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        // The Addons host normally registers its own catalog before opening
        // Studio. Use the actual labels here so hit tests measure the same UI.
        use crate::host::i18n::{Catalogs, register};
        register(Catalogs::json(&[(
            "en",
            include_bytes!("../../feature-extensions/locales/en.json"),
        )]));
        for prefix in [
            "ui.",
            "library.",
            "game.",
            "settings.",
            "manage.",
            "shell.",
            "bigpicture.",
        ] {
            crate::host::i18n::register(crate::host::i18n::WORKSPACE_CATALOGS.scoped(prefix));
        }
    });
}
