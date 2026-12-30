//! Native filter order, on/off switches and retained strength sliders.
use gpui_kit::assets::IconName;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{StyledExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement as _, ParentElement as _,
    Styled as _, Subscription, Window, div, rems,
};
use irori_settings_schema::VkBasaltSettings;
use irori_ui::{
    UiColors,
    components::{CapsuleBtn, CapsuleBtnVariant},
    i18n::t,
};

use super::VkBasaltPanel;
use crate::graphics_mods::{CapsuleBtnExt as _, dyn_id};
use crate::reshade::card;

pub(super) struct Strength {
    pub key: &'static str,
    pub state: Entity<SliderState>,
}

fn set_level(settings: &mut VkBasaltSettings, key: &str, value: u8) {
    match key {
        "cas" => settings.cas = value,
        "dls" => settings.dls = value,
        "fxaa" => settings.fxaa = value,
        "smaa" => settings.smaa = value,
        _ => {}
    }
}

fn reorder(settings: &mut VkBasaltSettings, key: &str, up: bool) {
    let mut order = settings.ordered_builtins().map(|(slug, _)| slug);
    let Some(idx) = order.iter().position(|slug| *slug == key) else {
        return;
    };
    let Some(target) = idx
        .checked_add_signed(if up { -1 } else { 1 })
        .filter(|i| *i < order.len())
    else {
        return;
    };
    order.swap(idx, target);
    settings.builtin_order = if order
        == VkBasaltSettings::default()
            .ordered_builtins()
            .map(|(slug, _)| slug)
    {
        Vec::new()
    } else {
        order.into_iter().map(str::to_owned).collect()
    };
}

impl Strength {
    pub(super) fn new(
        key: &'static str,
        level: u8,
        window: &mut Window,
        cx: &mut Context<VkBasaltPanel>,
    ) -> (Self, Subscription) {
        let initial = if level == 0 { 60 } else { level.min(100) };
        let state = cx.new(|_| {
            SliderState::new()
                .min(1.)
                .max(100.)
                .step(1.)
                .default_value(f32::from(initial))
        });
        let sub = cx.subscribe_in(
            &state,
            window,
            move |this, _, event: &SliderEvent, _, cx| match event {
                SliderEvent::Change(_) => cx.notify(),
                SliderEvent::Release(v) => {
                    this.update_settings(cx, |s| set_level(s, key, v.start().round() as u8))
                }
            },
        );
        (Self { key, state }, sub)
    }
}

impl VkBasaltPanel {
    pub(super) fn builtin_rows(
        &self,
        settings: &VkBasaltSettings,
        highlight: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let items = settings.ordered_builtins();
        let mut rows = Vec::new();
        let c = UiColors::of(cx);
        for (i, (key, value)) in items.into_iter().enumerate() {
            let Some(strength) = self.strengths.iter().find(|v| v.key == key) else {
                continue;
            };
            let (name, tip) = match key {
                "cas" => (
                    t("settings.postfx.vkbasalt.effect.cas_short"),
                    t("settings.postfx.vkbasalt.effect.cas_help"),
                ),
                "dls" => (
                    t("settings.postfx.vkbasalt.effect.dls_short"),
                    t("settings.postfx.vkbasalt.effect.dls_help"),
                ),
                "fxaa" => (
                    t("settings.postfx.vkbasalt.effect.fxaa_short"),
                    t("settings.postfx.vkbasalt.effect.fxaa_help"),
                ),
                _ => (
                    t("settings.postfx.vkbasalt.effect.smaa_short"),
                    t("settings.postfx.vkbasalt.effect.smaa_help"),
                ),
            };
            let arrow = |up: bool| {
                let (suffix, icon, label) = if up {
                    ("up", IconName::ArrowUp, t("settings.media.move_up"))
                } else {
                    ("down", IconName::ArrowDown, t("settings.media.move_down"))
                };
                CapsuleBtn::new(
                    dyn_id(format!("vkb-{key}-{suffix}")),
                    CapsuleBtnVariant::Ghost,
                )
                .with_icon(icon)
                .tip_a11y(label)
                .debug(format!("vkb-{key}-{suffix}"))
                .on_click_fn(cx.listener(move |this, _, _, cx| {
                    this.update_settings(cx, |s| reorder(s, key, up))
                }))
            };
            let current = strength.state.read(cx).value().start().round() as u8;
            let toggle = Switch::new(dyn_id(format!("vkb-{key}")))
                .checked(value > 0)
                .accessibility_label(name.clone())
                .on_change(cx.listener(move |this, on: &bool, _, cx| {
                    this.update_settings(cx, |s| set_level(s, key, if *on { current } else { 0 }))
                }));
            rows.push(
                card::row()
                    .when(highlight && value > 0, |r| {
                        r.bg(c.warning.opacity(0.08))
                            .border_l_2()
                            .border_color(c.warning)
                    })
                    .child(
                        h_flex()
                            .gap_1()
                            .min_w_0()
                            .child(div().text_sm().font_semibold().child(format!(
                                "{}. {}",
                                i + 1,
                                name
                            )))
                            .child(irori_ui::tooltip::info_tip(key, tip, cx)),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .when(i > 0, |r| r.child(arrow(true)))
                            .when(i + 1 < items.len(), |r| r.child(arrow(false)))
                            .child(toggle),
                    )
                    .into_any_element(),
            );
            if value > 0 {
                rows.push(
                    card::row()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .child(t("settings.postfx.vkbasalt.strength")),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .w(rems(11.5))
                                .child(
                                    Slider::new(&strength.state)
                                        .accessibility_label(name)
                                        .flex_1(),
                                )
                                .child(
                                    div()
                                        .w(rems(2.8))
                                        .text_right()
                                        .text_sm()
                                        .child(format!("{current}%")),
                                ),
                        )
                        .into_any_element(),
                );
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_disabled_filter_preserves_strengths_and_respects_boundaries() {
        let mut s = VkBasaltSettings {
            cas: 65,
            ..Default::default()
        };
        reorder(&mut s, "dls", false);
        assert!(s.builtin_order.is_empty());
        reorder(&mut s, "dls", true);
        set_level(&mut s, "dls", 37);
        assert_eq!(
            s.ordered_builtins(),
            [("smaa", 0), ("fxaa", 0), ("dls", 37), ("cas", 65)]
        );
        reorder(&mut s, "cas", true);
        assert!(s.builtin_order.is_empty());
    }
}
