//! Stage for the performance overlay.
use super::*;
impl HudPreview {
    pub(super) fn studio_stage(&self, stage: Div, cx: &mut Context<Self>) -> Div {
        use gpui_kit::component::{
            Selectable as _, Sizable as _,
            button::{Button, ButtonVariants as _},
        };
        let wash = gpui_kit::hsla(0.62, 0.42, 0.08, 0.89);
        let scenes = [
            (
                "hud-scene-dark",
                PreviewScene::Dark,
                IconName::Moon,
                "settings.hud.preview.scene.dark",
            ),
            (
                "hud-scene-mixed",
                PreviewScene::Mixed,
                IconName::MoonStar,
                "settings.hud.preview.scene.mixed",
            ),
            (
                "hud-scene-bright",
                PreviewScene::Bright,
                IconName::Sun,
                "settings.hud.preview.scene.bright",
            ),
        ];
        let controls = h_flex()
            .absolute()
            .bottom_3()
            .left_3()
            .bg(wash)
            .rounded_full()
            .p_0p5()
            .children(scenes.map(|(id, scene, icon, key)| {
                Button::new(id)
                    .ghost()
                    .small()
                    .rounded_full()
                    .icon(icon)
                    .tooltip(t(key))
                    .selected(self.scene == scene)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_scene(scene, cx)))
            }));
        let mut top = h_flex().absolute().top_3().left_3().gap_2().items_center();
        if let Some(btn) = self.cube_button(cx) {
            top = top.child(div().rounded_full().bg(wash).child(btn));
        }
        #[cfg(target_os = "linux")]
        if self.next_updates.is_some() {
            top = top.child(
                Button::new("cube-toggle")
                    .small()
                    .rounded_full()
                    .icon(IconName::Eye)
                    .tooltip(t("settings.hud.shortcut_title"))
                    .on_click(cx.listener(|this, _, _, _| {
                        if let Some(tx) = &this.next_updates
                            && tx
                                .send(irori_runtime::next_hud::CubeCommand::Toggle)
                                .is_err()
                        {
                            tracing::debug!("Next test window has already closed");
                        }
                    })),
            );
        }
        if self.cache.no_display {
            top = top.child(Pill::neutral(t("settings.hud.preview.hidden_badge")));
        }
        let view = cx.entity();
        let measure = gpui_kit::canvas(
            move |bounds, _, cx| {
                let width = f32::from(bounds.size.width);
                view.update(cx, |this, cx| {
                    if (this.stage_width - width).abs() > 1. {
                        this.stage_width = width;
                        cx.notify();
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        stage
            .child(measure)
            .max_w_full()
            .h(gpui_kit::px(
                self.stage_width * self.monitor_size.1 as f32 / self.monitor_size.0.max(1) as f32,
            ))
            .min_h(rems(20.))
            .px_3()
            .py(rems(3.45))
            .child(top)
            .child(controls)
    }
}
