//! Stage for the performance overlay.
use super::*;
use irori_ui::style::{TEXT_CONTRAST, legible_towards};

const WASH: Hsla = gpui_kit::hsla(0.62, 0.42, 0.08, 0.89);
const SCENE_HOVER: Hsla = gpui_kit::hsla(0., 0., 1., 0.13);
const SCENE_PRESSED: Hsla = gpui_kit::hsla(0., 0., 1., 0.22);

fn scene_ink(preferred: Hsla) -> Hsla {
    // The strip stays dark even in a light theme. A pressed button over
    // white artwork is the brightest background for an unselected icon.
    let white = gpui_kit::white();
    legible_towards(
        preferred,
        &[white.blend(WASH).blend(SCENE_PRESSED)],
        TEXT_CONTRAST,
        white,
    )
}

impl HudPreview {
    pub(super) fn studio_stage(&self, stage: Div, cx: &mut Context<Self>) -> Div {
        use gpui_kit::component::{
            Selectable as _, Sizable as _,
            button::{Button, ButtonCustomVariant, ButtonVariants as _},
        };
        let idle = ButtonCustomVariant::new(cx)
            .foreground(scene_ink(cx.theme().secondary_foreground))
            .hover(SCENE_HOVER)
            .active(SCENE_PRESSED);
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
            .bg(WASH)
            .rounded_full()
            .p_0p5()
            .children(scenes.map(|(id, scene, icon, key)| {
                let selected = self.scene == scene;
                Button::new(id)
                    .ghost()
                    .when(!selected, |button| button.custom(idle))
                    .small()
                    .rounded_full()
                    .icon(icon)
                    .tooltip(t(key))
                    .selected(selected)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_scene(scene, cx)))
            }));
        let mut top = h_flex().absolute().top_3().left_3().gap_2().items_center();
        if let Some(btn) = self.cube_button(cx) {
            top = top.child(div().rounded_full().bg(WASH).child(btn));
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::component::{Theme, ThemeMode};
    use irori_ui::style::{ICON_CONTRAST, contrast};

    #[gpui_kit::test]
    fn scene_icons_read_on_the_stage_in_both_themes(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            for mode in [ThemeMode::Light, ThemeMode::Dark] {
                Theme::change(mode, None, cx);
                let theme = cx.theme();
                let ink = scene_ink(theme.secondary_foreground);
                for backdrop in [gpui_kit::black(), rgb(0x4F7AA8).into(), gpui_kit::white()] {
                    let strip = backdrop.blend(WASH);
                    for bg in [strip, strip.blend(SCENE_HOVER), strip.blend(SCENE_PRESSED)] {
                        let ratio = contrast(ink, bg);
                        assert!(ratio >= ICON_CONTRAST, "scene icon {mode:?} {bg:?} {ratio}");
                    }
                    let selected = strip.blend(theme.secondary_active);
                    assert!(contrast(theme.secondary_foreground, selected) >= ICON_CONTRAST);
                }
            }
        });
    }
}
