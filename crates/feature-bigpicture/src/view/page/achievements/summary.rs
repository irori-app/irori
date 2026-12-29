//! Thin `BigPictureView` wiring for the fallback Achievements summary view;
//! stateless rendering lives in `irori_ui_bigpicture::ach_summary`.

use gpui_kit::{AnyElement, Context, Window};
use irori_services::GameAchievements;

use crate::view::{BigPictureView, Colors};

impl BigPictureView {
    pub(super) fn render_summary_achievements(
        &self,
        cached: Option<&GameAchievements>,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        irori_ui_bigpicture::ach_summary::render_summary_achievements(
            cached,
            &self.image_cache,
            c,
            window,
            cx,
        )
    }
}
