//! Keep the form alive in Settings only. The HUD can observe its changes without owning it.
use super::{JumpToField, SettingsForm};
use gpui_kit::{
    AnyElement, App, Context, Entity, IntoElement as _, Subscription, WeakEntity, Window, div,
};
use irori_ui::hooks::{
    HudPanelHandle,
    tuning::{AppCallback, FrameRateHost},
};
use std::rc::Rc;

struct Host(WeakEntity<SettingsForm>);
impl FrameRateHost for Host {
    fn gamescope(&self, cx: &App) -> bool {
        self.0
            .upgrade()
            .is_some_and(|f| f.read(cx).fps_gamescope_on())
    }
    fn cap(&self, cx: &App) -> Option<u32> {
        self.0.upgrade()?.read(cx).selected_fps_cap()
    }
    fn render(&self, w: &mut Window, cx: &mut App) -> AnyElement {
        let Some(form) = self.0.upgrade() else {
            return div().into_any_element();
        };
        form.update(cx, |f, cx| {
            f.render_frame_rate_card(w, cx).into_any_element()
        })
    }
    fn open_gamescope(&self, cx: &mut App) {
        if let Some(form) = self.0.upgrade()
            && let Some(spec) = crate::registry::find("gamescope.iroriEnabled")
        {
            form.update(cx, |_, cx| cx.emit(JumpToField(spec)));
        }
    }
    fn observe(&self, notify: AppCallback, cx: &mut App) -> Subscription {
        cx.observe(
            &self.0.upgrade().expect("form is alive during HUD creation"),
            move |_, cx| notify(cx),
        )
    }
}
impl SettingsForm {
    pub(crate) fn bind_hud(form: &Entity<Self>, h: &HudPanelHandle, cx: &mut App) {
        (h.bind_frame_rate)(Rc::new(Host(form.downgrade())), cx);
    }
    pub(crate) fn show_fps_overview(&mut self, path: &str, cx: &mut Context<Self>) {
        self.focus_limiter(path, cx);
        if let Some(show) = &self.hud_overview {
            show(cx);
        }
    }
}
