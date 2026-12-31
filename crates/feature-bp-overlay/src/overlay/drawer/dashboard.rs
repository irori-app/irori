//! Root pages share a game identity, then show the hardware behind each control.
use super::{
    DrawerRow as Row, DrawerTab as Tab, OverlayDrawerView, rows::RowAccessory as Accessory,
};
use crate::gamepad::GamepadInput;
use gpui_kit::assets::IconName as I;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, linear_color_stop,
    linear_gradient, rems,
};
use irori_ui::i18n::t;
use irori_ui_bigpicture::{
    Colors,
    glyphs::{active_kind, glyph},
    performance::scene,
    row_helpers::{bp_dot, bp_selectable_style},
};

impl OverlayDrawerView {
    pub(super) fn dashboard(&self, compact: bool, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let tab = self.stack.root_tab();
        let playing = irori_ui::backend(cx)
            .playing_for(&self.game_id)
            .map(super::chrome::format_session_elapsed);
        if compact {
            return h_flex()
                .w_full()
                .flex_shrink_0()
                .h(rems(2.7))
                .gap_2()
                .px_3()
                .rounded(rems(0.8))
                .bg(c.foreground.opacity(0.06))
                .child(bp_dot(0.48, c.green))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_semibold()
                        .child(self.game_title.clone()),
                )
                .children(
                    playing.map(|time| div().text_sm().text_color(c.muted_foreground).child(time)),
                )
                .into_any_element();
        }
        let wide = matches!(tab, Tab::Menu | Tab::Performance);
        let hero = if wide { 5.75 } else { 8.8 };
        let title = self.game_title.clone();
        let content = h_flex().relative().size_full().px_4().gap_3().child(
            v_flex()
                .min_w_0()
                .flex_1()
                .gap_1()
                .child(
                    h_flex()
                        .gap_1p5()
                        .text_sm()
                        .font_semibold()
                        .text_color(c.foreground.opacity(0.85))
                        .child(bp_dot(0.48, c.green))
                        .child(t("bigpicture.overlay.drawer.running"))
                        .children(playing.map(|v| div().child(format!("·  {v}")))),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(rems(1.42))
                        .font_bold()
                        .child(title),
                ),
        );
        let identity = h_flex()
            .relative()
            .overflow_hidden()
            .flex_shrink_0()
            .w_full()
            .h(rems(hero))
            .rounded(rems(1.0))
            .border_1()
            .border_color(c.foreground.opacity(0.12))
            .child(scene(Some(&self.game_id), c, 1., cx))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(rems(1.))
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(c.background.opacity(0.97), 0.),
                        linear_color_stop(c.background.opacity(if wide { 0.04 } else { 0.14 }), 1.),
                    )),
            )
            .child(content);
        if wide {
            return identity.into_any_element();
        }
        let detail = match tab {
            Tab::Audio => self.audio_banner(c),
            Tab::Controllers => self.controller_banner(c, cx),
            Tab::System => self.screen_banner(c, cx),
            _ => return identity.into_any_element(),
        };
        v_flex()
            .flex_shrink_0()
            .gap_3()
            .child(identity)
            .child(detail)
            .into_any_element()
    }

    fn audio_banner(&self, c: Colors) -> Div {
        let volume = self.game_audio.system;
        let level = volume
            .filter(|v| !v.muted)
            .map_or(0, |v| v.percent.min(100));
        let meter = h_flex()
            .gap(rems(0.135))
            .w_full()
            .items_center()
            .justify_center()
            .children((0..32).map(|i| {
                let height = 0.36
                    + (i as f32 * 0.55).sin().abs() * 1.28
                    + 0.42 * (i as f32 * 1.71).sin().abs();
                div()
                    .flex_1()
                    .rounded_full()
                    .h(rems(height))
                    .bg(if i * 100 < level * 32 {
                        c.blue
                    } else {
                        c.foreground.opacity(0.14)
                    })
            }));
        v_flex()
            .flex_shrink_0()
            .gap_4()
            .p_4()
            .rounded(rems(1.))
            .bg(c.blue.opacity(0.09))
            .border_1()
            .border_color(c.blue.opacity(0.2))
            .child(
                h_flex()
                    .gap_3()
                    .child(Icon::new(I::Speaker).size(rems(2.12)).text_color(c.blue))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .text_color(c.muted_foreground)
                            .child(t("bigpicture.overlay.drawer.audio_outputs"))
                            .child(
                                div()
                                    .truncate()
                                    .text_color(c.foreground)
                                    .font_bold()
                                    .text_size(rems(1.22))
                                    .child(self.device_label(false)),
                            ),
                    )
                    .children(volume.map(|v| {
                        div().text_lg().font_bold().child(if v.muted {
                            t("bigpicture.overlay.muted")
                        } else {
                            format!("{level}%").into()
                        })
                    })),
            )
            .child(meter)
    }

    fn controller_banner(&self, c: Colors, cx: &Context<Self>) -> Div {
        let kind = active_kind(cx);
        let title = crate::gamepad::model(cx)
            .and_then(|m| {
                m.read(cx)
                    .primary()
                    .map(|p| SharedString::from(p.name.clone()))
            })
            .unwrap_or_else(|| t("bigpicture.quick.no_controllers"));
        let commands = [
            (GamepadInput::Confirm, "bigpicture.hint.select"),
            (GamepadInput::Back, "bigpicture.hint.back"),
            (GamepadInput::Left, "bigpicture.hint.change"),
        ];
        let shortcuts = commands.into_iter().map(|(key, label)| {
            h_flex()
                .gap_1()
                .min_w_0()
                .child(glyph(key, kind, c, cx))
                .when(key == GamepadInput::Left, |d| {
                    d.child(glyph(GamepadInput::Right, kind, c, cx))
                })
                .child(div().truncate().text_sm().font_semibold().child(t(label)))
        });
        v_flex()
            .flex_shrink_0()
            .gap_3()
            .rounded(rems(1.0))
            .border_1()
            .border_color(c.primary.opacity(0.21))
            .bg(c.primary.opacity(0.065))
            .p_4()
            .child(
                h_flex()
                    .gap_4()
                    .child(Icon::new(I::Gamepad2).text_color(c.primary).size(rems(4.4)))
                    .child(
                        v_flex()
                            .min_w_0()
                            .flex_1()
                            .gap_1()
                            .child(div().text_sm().text_color(c.muted_foreground).child(t(
                                if kind.is_some() {
                                    "bigpicture.quick.tab.controllers"
                                } else {
                                    "bigpicture.overlay.drawer.keyboard"
                                },
                            )))
                            .child(div().line_clamp(2).text_lg().font_bold().child(title)),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .gap_1()
                    .pt_3()
                    .border_t_1()
                    .border_color(c.foreground.opacity(0.1))
                    .children(shortcuts),
            )
    }

    fn screen_banner(&self, c: Colors, cx: &mut Context<Self>) -> Div {
        let spec = self.row_spec(&Row::DisplaySummary, cx);
        let summary = match spec.accessory {
            Accessory::Badge(v) | Accessory::Chevron(Some(v)) => v,
            _ => cx.compositor_name().to_owned().into(),
        };
        let bezel = c.foreground.opacity(0.7);
        let thumb = v_flex()
            .items_center()
            .flex_shrink_0()
            .child(
                div()
                    .relative()
                    .rounded(rems(0.45))
                    .overflow_hidden()
                    .w(rems(8.2))
                    .h(rems(4.6))
                    .border_2()
                    .border_color(bezel)
                    .child(scene(Some(&self.game_id), c, 0.32, cx)),
            )
            .child(div().w(rems(0.68)).h(rems(0.5)).bg(bezel))
            .child(div().w(rems(3.2)).h(rems(0.17)).rounded_full().bg(bezel));
        h_flex()
            .flex_shrink_0()
            .gap_4()
            .p_4()
            .rounded(rems(1.))
            .bg(c.green.opacity(0.065))
            .border_1()
            .border_color(c.green.opacity(0.22))
            .child(thumb)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(c.green)
                            .child(spec.label),
                    )
                    .child(div().text_lg().font_bold().line_clamp(2).child(summary)),
            )
    }

    pub(super) fn audio_level(
        &self,
        row_ix: usize,
        row: &Row,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let spec = self.row_spec(row, cx);
        let Accessory::Level { percent, muted } = spec.accessory else {
            return None;
        };
        let target = row.clone();
        let arrow = |step: isize| {
            let row = row.clone();
            h_flex()
                .id(SharedString::from(format!("ov-level-{row_ix}-{step}")))
                .cursor_pointer()
                .size(rems(2.15))
                .justify_center()
                .rounded(rems(0.65))
                .bg(c.foreground.opacity(0.08))
                .hover(|s| s.bg(c.foreground.opacity(0.2)))
                .on_click(cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    v.stack.set_focused_row(row_ix);
                    v.adjust_row(&row, step, cx);
                }))
                .child(Icon::new(if step > 0 { I::Plus } else { I::Minus }).size(rems(1.05)))
        };
        let color = if muted {
            c.muted_foreground
        } else if focused {
            c.primary
        } else {
            c.blue
        };
        let base = v_flex()
            .id(spec.id)
            .role(Role::MenuItem)
            .aria_selected(focused)
            .cursor_pointer()
            .flex_shrink_0()
            .p_3()
            .gap_2()
            .rounded(rems(0.9))
            .border_2()
            .on_mouse_move(cx.listener(move |v, _, _, cx| {
                if v.stack.focused_row() != row_ix {
                    v.stack.set_focused_row(row_ix);
                    cx.notify()
                }
            }))
            .on_click(cx.listener(move |v, _, _, cx| {
                v.stack.set_focused_row(row_ix);
                v.activate_row(target.clone(), cx);
            }));
        Some(
            bp_selectable_style(base, focused, false, c)
                .child(
                    h_flex()
                        .gap_2()
                        .text_color(color)
                        .child(Icon::new(spec.icon).size(rems(1.35)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_semibold()
                                .text_color(c.foreground)
                                .child(spec.label),
                        )
                        .child(div().font_bold().text_lg().child(if muted {
                            t("bigpicture.overlay.muted")
                        } else {
                            format!("{percent}%").into()
                        })),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(arrow(-1))
                        .child(div().flex_1().child(
                            irori_ui_bigpicture::tab_rail::bp_progress_bar(
                                percent as f32 / 100.,
                                0.48,
                                color,
                                c,
                            ),
                        ))
                        .child(arrow(1)),
                )
                .into_any_element(),
        )
    }
}

impl OverlayDrawerView {
    pub(super) fn profile_picker(
        &self,
        ix: usize,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use super::profiles::Preset::{self, *};
        let mut grid = v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_2()
            .rounded(rems(1.))
            .border_2()
            .border_color(if focused {
                c.primary
            } else {
                c.foreground.opacity(0.1)
            })
            .p_2();
        for group in Preset::ALL.chunks(2) {
            let tiles = group.iter().copied().map(|preset| {
                let selected = preset == self.draft.preset;
                let ink = if selected {
                    c.primary_foreground
                } else {
                    c.foreground
                };
                let icon = match preset {
                    Economy => I::Moon,
                    Balanced => I::Gauge,
                    Performance => I::Zap,
                    Cinema => I::Video,
                    Competitive => I::Trophy,
                    Custom => I::SlidersHorizontal,
                };
                h_flex()
                    .id(SharedString::from(format!("ov-choose-{preset:?}")))
                    .role(Role::Button)
                    .aria_selected(selected)
                    .flex_1()
                    .min_w_0()
                    .h(rems(3.1))
                    .rounded(rems(0.68))
                    .gap_2()
                    .px_2()
                    .cursor_pointer()
                    .bg(if selected {
                        c.primary
                    } else {
                        c.foreground.opacity(0.075)
                    })
                    .text_color(ink)
                    .when(!selected, |d| d.hover(|s| s.bg(c.foreground.opacity(0.15))))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.stack.set_focused_row(ix);
                        v.set_preset(preset, cx);
                        cx.notify()
                    }))
                    .child(Icon::new(icon).size(rems(1.2)).text_color(ink))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .line_clamp(2)
                            .font_semibold()
                            .text_size(rems(0.9))
                            .child(preset.label()),
                    )
            });
            grid = grid.child(h_flex().w_full().gap_2().children(tiles));
        }
        grid.into_any_element()
    }
}
