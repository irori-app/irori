//! Current display and optional mode picker.
use super::{OverlayDrawerView, rows::DrawerRowSpec};
use gpui_kit::{App, SharedString, assets::IconName};
use irori_ui::i18n::t;
impl OverlayDrawerView {
    pub(super) fn display_summary_row_spec(&self, cx: &App) -> DrawerRowSpec {
        #[cfg(target_os = "linux")]
        let output = cx
            .try_global::<super::DrawerGlobal>()
            .and_then(|g| g.open.as_ref())
            .map(|open| open.meta.metrics.bounds);
        #[cfg(not(target_os = "linux"))]
        let output = None;
        let summary = output
            .or_else(|| cx.primary_display().map(|d| d.visible_bounds()))
            .map(|bounds| {
                let sz = bounds.size;
                format!(
                    "{}x{} · {}",
                    f32::from(sz.width).round() as u32,
                    f32::from(sz.height).round() as u32,
                    cx.compositor_name()
                )
            })
            .unwrap_or_else(|| cx.compositor_name().to_owned());
        if irori_ui::backend(cx).hw.supports_display_mode_switch() {
            DrawerRowSpec::chevron(
                "ov-sys-display",
                IconName::Monitor,
                t("bigpicture.overlay.drawer.display"),
                Some(SharedString::from(summary)),
            )
        } else {
            DrawerRowSpec::badge(
                "ov-sys-display",
                IconName::Monitor,
                t("bigpicture.overlay.drawer.display"),
                SharedString::from(summary),
            )
        }
    }
}
