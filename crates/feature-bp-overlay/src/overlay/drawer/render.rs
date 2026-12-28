//! Rendering for the transparent LayerShell in-game overlay drawer (~30 rem).

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::settings::OverlaySide;
use irori_ui::i18n::t;

use super::rows::RowAccessory;
use super::state::{DrawerItem, DrawerPane, DrawerRow, DrawerTab};
use super::{OverlayDrawerView, metrics};
use crate::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::row_helpers::{
    bp_chip, bp_divider, bp_h_box, bp_muted_xs, bp_selectable_style, bp_stepper_chip, bp_subtext,
    bp_tint, bp_toggle_pill,
};
use irori_ui_bigpicture::tab_rail::{bp_modal_surface, bp_progress_bar};

impl OverlayDrawerView {
    pub(super) fn render_drawer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The component root restores theme zoom every frame. Override it on
        // this window only, using the same logical height as the surface.
        let visible = irori_ui::style::visible_size(window);
        let fallback = || metrics::drawer_rem(visible.height, metrics::base_rem(cx));
        #[cfg(target_os = "linux")]
        let rem = super::tracking::current(window.window_handle(), cx)
            .map_or_else(fallback, |open| open.meta.metrics.rem());
        #[cfg(not(target_os = "linux"))]
        let rem = fallback();
        window.set_rem_size(rem);

        let c = Colors::base(cx);
        let side = self.side;
        let pane = self.stack.current();
        let items = self.current_items(cx);
        self.stack.clamp_focus(items.len());
        let focused_ix = self.stack.focused_row();
        self.update_appearance(&items, c, window, cx);
        let layout = (visible, rem);
        if !items.is_empty() && self.last_layout.replace(layout) != Some(layout) && focused_ix > 0 {
            // ScrollHandle only knows the new viewport after this layout pass.
            cx.on_next_frame(window, move |this, _, cx| {
                if this.stack.current() == pane {
                    this.scroll.scroll_to_item(this.stack.focused_row());
                    cx.notify();
                }
            });
        }
        let kind = active_kind(cx);

        let header = self.render_header(pane, c, cx);
        let tab_rail = pane.is_root().then(|| self.render_tab_rail(kind, c, cx));
        let body = self.render_pane_body(pane, &items, focused_ix, c, cx);
        let status = self.status_banner.as_ref().map(|(msg, is_err)| {
            let tint = if *is_err { c.danger } else { c.primary };
            bp_h_box(0.55, tint.opacity(0.16), tint.opacity(0.45))
                .debug_selector(|| "overlay-status".into())
                .px_3()
                .py_1p5()
                .child(
                    div()
                        .text_xs()
                        .min_w_0()
                        .line_clamp(2)
                        .font_medium()
                        .text_color(c.foreground)
                        .child(msg.clone()),
                )
        });
        let footer = self.render_footer(pane, kind, c, cx);

        let mut panel = div()
            .id("irori-ingame-overlay-drawer")
            .track_focus(&self.focus)
            .debug_selector(|| "overlay-panel".into())
            .size_full()
            .flex()
            .flex_col()
            .bg(bp_modal_surface(c, 0.96, 0.98, cx))
            .border_color(c.foreground.opacity(0.18))
            .when(side != OverlaySide::Left, |d| d.border_l_1())
            .when(side == OverlaySide::Left, |d| d.border_r_1())
            .p_4()
            .gap_3()
            .when(visible.height / rem < metrics::COMPACT_HEIGHT_REM, |d| {
                d.p_2().gap_1p5()
            })
            .child(header)
            .children(tab_rail)
            .child(bp_divider(c))
            .child(body)
            .children(status)
            .child(bp_divider(c))
            .child(footer);

        if self.physical_keyboard && pane.is_keyboard() {
            panel = panel.capture_key_down(cx.listener(
                |this, event: &gpui_kit::KeyDownEvent, _, cx| {
                    this.handle_physical_key_down(event, cx);
                },
            ));
        }

        #[cfg(windows)]
        if !pane.is_keyboard() || !self.physical_keyboard {
            panel = panel.capture_key_down(cx.listener(
                |this, event: &gpui_kit::KeyDownEvent, _, cx| {
                    if this.navigate_by_key(&event.keystroke, cx) {
                        cx.stop_propagation();
                    }
                },
            ));
        }

        div()
            .image_cache(self.image_cache.clone())
            .size_full()
            .child(panel)
            .into_any_element()
    }

    fn render_header(&self, pane: DrawerPane, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let elapsed = irori_ui::backend(cx)
            .playing_for(&self.game_id)
            .map(format_session_elapsed);
        let title_text = if pane.is_root() {
            SharedString::from(self.game_title.clone())
        } else {
            pane.title()
        };
        let subtitle = if pane.is_root() {
            elapsed.unwrap_or_else(|| t("bigpicture.overlay.drawer.live_badge"))
        } else {
            SharedString::from(self.game_title.clone())
        };

        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .when(!pane.is_root(), |d| {
                        d.child(
                            h_flex()
                                .id("overlay-drawer-back")
                                .cursor_pointer()
                                .size(rems(2.0))
                                .justify_center()
                                .items_center()
                                .rounded_full()
                                .bg(c.foreground.opacity(0.08))
                                .hover(|s| s.bg(c.foreground.opacity(0.14)))
                                .on_click(cx.listener(|this, _, _, cx| this.go_back(cx)))
                                .child(
                                    Icon::new(IconName::ChevronLeft)
                                        .small()
                                        .text_color(c.foreground),
                                ),
                        )
                    })
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_base()
                                    .font_semibold()
                                    .line_clamp(2)
                                    .text_color(c.foreground)
                                    .child(title_text),
                            )
                            .child(bp_muted_xs(subtitle, c).truncate()),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1p5()
                    .child(bp_chip(
                        irori_ui_bigpicture::types::clock_text(),
                        c.foreground.opacity(0.08),
                        c.muted_foreground,
                    ))
                    .child(
                        h_flex()
                            .id("overlay-drawer-close")
                            .debug_selector(|| "overlay-close".into())
                            .cursor_pointer()
                            .size(rems(2.0))
                            .justify_center()
                            .items_center()
                            .rounded(rems(0.5))
                            .bg(c.foreground.opacity(0.08))
                            .hover(|s| s.bg(c.foreground.opacity(0.14)))
                            .on_click(cx.listener(|this, _, _, cx| (this.on_close)(cx)))
                            .child(Icon::new(IconName::Close).small().text_color(c.foreground)),
                    ),
            )
            .into_any_element()
    }

    fn render_tab_rail(
        &self,
        kind: Option<crate::gamepad::ControllerKind>,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_tab = self.stack.root_tab();
        let (prev_g, next_g) = (
            glyph(GamepadInput::PrevPage, kind, c, cx),
            glyph(GamepadInput::NextPage, kind, c, cx),
        );
        bp_h_box(
            0.75,
            bp_tint(c.background, c, 0.44, 0.30),
            c.foreground.opacity(0.08),
        )
        .id("overlay-drawer-tabs")
        .role(Role::TabList)
        .p_1()
        .gap_1()
        .child(div().px_1().flex_shrink_0().child(prev_g))
        .children(DrawerTab::ALL.into_iter().map(|tab| {
            let active = active_tab == tab;
            h_flex()
                .id(SharedString::from(format!("overlay-drawer-tab-{tab:?}")))
                .role(Role::Tab)
                .aria_selected(active)
                .flex_1()
                .w_0()
                .h(rems(2.15))
                .justify_center()
                .items_center()
                .rounded(rems(0.55))
                .cursor_pointer()
                .map(|d| {
                    if active {
                        d.bg(c.primary).text_color(c.primary_foreground).shadow_sm()
                    } else {
                        d.text_color(c.muted_foreground)
                            .hover(|s| s.bg(c.foreground.opacity(0.08)).text_color(c.foreground))
                    }
                })
                .child(Icon::new(tab.icon()).small())
                .on_click(cx.listener(move |this, _, _, cx| this.select_tab(tab, cx)))
        }))
        .child(div().px_1().flex_shrink_0().child(next_g))
        .into_any_element()
    }

    fn render_pane_body(
        &self,
        pane: DrawerPane,
        items: &[DrawerItem],
        focused_ix: usize,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let DrawerPane::Keyboard(purpose) = pane {
            return div()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(self.render_keyboard_pane(purpose, c, cx))
                .into_any_element();
        }
        // Keep one direct child per `DrawerItem` on the scroll container so
        // `self.scroll.scroll_to_item(self.stack.focused_row())` maps 1:1.
        let row_els = items.iter().enumerate().map(|(ix, item)| {
            let row_el = self.render_row(ix, &item.row, ix == focused_ix, c, cx);
            match item.section {
                Some(section) => v_flex()
                    .flex_shrink_0()
                    .gap_1()
                    .when(ix > 0, |d| d.pt_1p5())
                    .child(
                        div()
                            .px_1()
                            .text_xs()
                            .font_semibold()
                            .text_color(c.muted_foreground)
                            .child(section.label()),
                    )
                    .child(row_el)
                    .into_any_element(),
                None => row_el,
            }
        });
        let extra = match pane {
            DrawerPane::Achievements => Some(self.render_achievements_body(c)),
            DrawerPane::Notes => Some(self.render_notes_list(c)),
            DrawerPane::Captures => Some(self.render_captures_list(c)),
            _ => None,
        };
        v_flex()
            .id("overlay-drawer-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .gap_1p5()
            .children(row_els)
            .children(extra.map(|el| div().pt_1().child(el)))
            .into_any_element()
    }

    fn render_row(
        &self,
        row_ix: usize,
        row: &DrawerRow,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use irori_ui::pack_theme::drawer::Effect;
        let spec = self.row_spec(row, cx);
        let appearance = self
            .appearance
            .filter(|_| !super::appearance::native(row, spec.danger));
        let style = appearance.and_then(|a| a.style);
        let mix = appearance.and_then(|a| a.mix).filter(|_| focused);
        let c = appearance.map_or(c, |a| a.colors);
        let row_click = row.clone();
        let accessory = render_accessory(spec.accessory, focused, c);
        let icon_color = if spec.danger {
            c.danger
        } else if focused || spec.accent {
            c.primary
        } else {
            c.muted_foreground
        };
        let base = h_flex()
            .id(spec.id)
            .role(Role::MenuItem)
            .aria_selected(focused)
            .w_full()
            .flex_shrink_0()
            .h(rems(2.95))
            .px_3()
            .gap_2p5()
            .items_center()
            .rounded(rems(0.65))
            .border_1()
            .cursor_pointer()
            .text_sm();

        bp_selectable_style(base, focused, spec.danger, c)
            .when(spec.accent && !focused, |d| {
                d.bg(c.primary.opacity(0.14))
                    .border_color(c.primary.opacity(0.45))
            })
            .when_some(style, |d, s| {
                d.rounded(rems(s.radius_rem))
                    .text_size(rems(1.0625 * s.typography_scale))
                    .when(focused, |d| d.border_color(c.primary))
            })
            .when_some(mix, |d, (effect, t)| match effect {
                Effect::None => d,
                Effect::Fade => d.bg(bp_tint(c.primary, c, 0.22 - 0.14 * t, 0.15 - 0.09 * t)),
                Effect::Tint => d.border_color(
                    c.primary
                        .blend(c.foreground.opacity(0.45 * t))
                        .opacity(if style.is_some() { 1.0 } else { 0.88 }),
                ),
            })
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.stack.focused_row() != row_ix {
                    this.motion.interrupt();
                    this.stack.set_focused_row(row_ix);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.motion.interrupt();
                this.stack.set_focused_row(row_ix);
                this.activate_row(row_click.clone(), cx);
            }))
            .child(Icon::new(spec.icon).small().text_color(icon_color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_medium()
                    .child(spec.label),
            )
            .children(accessory)
            .into_any_element()
    }

    fn render_footer(
        &self,
        pane: DrawerPane,
        kind: Option<crate::gamepad::ControllerKind>,
        c: Colors,
        cx: &App,
    ) -> AnyElement {
        let back_label = if pane.is_root() {
            t("bigpicture.action.resume")
        } else {
            t("bigpicture.hint.back")
        };
        h_flex()
            .debug_selector(|| "overlay-footer".into())
            .w_full()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(glyph(GamepadInput::Confirm, kind, c, cx))
                    .child(bp_muted_xs(t("bigpicture.hint.select"), c)),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(glyph(GamepadInput::Back, kind, c, cx))
                    .child(bp_muted_xs(back_label, c)),
            )
            .into_any_element()
    }
}

fn render_accessory(accessory: RowAccessory, focused: bool, c: Colors) -> Option<AnyElement> {
    match accessory {
        RowAccessory::None => None,
        RowAccessory::Chevron(value) => Some(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1p5()
                .children(value.map(|v| bp_subtext(v, c.muted_foreground)))
                .child(
                    Icon::new(IconName::ChevronRight)
                        .small()
                        .text_color(if focused {
                            c.primary
                        } else {
                            c.muted_foreground.opacity(0.65)
                        }),
                )
                .into_any_element(),
        ),
        RowAccessory::Toggle(on) => Some(bp_toggle_pill(on, c).into_any_element()),
        RowAccessory::Stepper(val) => Some(bp_stepper_chip(val, focused, c).into_any_element()),
        RowAccessory::Badge(val) => {
            Some(bp_chip(val, c.foreground.opacity(0.08), c.muted_foreground).into_any_element())
        }
        RowAccessory::VolumeBar { percent, muted } => Some(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .child(div().w(rems(4.5)).child(bp_progress_bar(
                    if muted { 0.0 } else { percent as f32 / 100.0 },
                    0.4,
                    c.primary,
                    c,
                )))
                .child(
                    div()
                        .w(rems(2.5))
                        .text_xs()
                        .font_semibold()
                        .text_color(if muted {
                            c.muted_foreground
                        } else {
                            c.foreground
                        })
                        .child(if muted {
                            t("bigpicture.toggle.off")
                        } else {
                            format!("{percent}%").into()
                        }),
                )
                .into_any_element(),
        ),
        RowAccessory::Check(active) => active.then(|| {
            Icon::new(IconName::Check)
                .small()
                .text_color(c.primary)
                .into_any_element()
        }),
    }
}

fn format_session_elapsed(dur: std::time::Duration) -> SharedString {
    let mins = dur.as_secs() / 60;
    let hours = mins / 60;
    let rem = mins % 60;
    if hours > 0 {
        format!("{hours}h {rem:02}m").into()
    } else {
        format!("{mins}m").into()
    }
}
