//! Rendering for the unified 4-tab Right Quick Access sidebar (Menu,
//! Performance, Audio, Controllers) with frosted glass surface, two-column
//! console rows (label left, switch/stepper/badge/chevron right), integrated
//! media transport + volume bar, and a pinned Power footer on Menu.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, ScrollWheelEvent, SharedString, StatefulInteractiveElement as _,
    Styled as _, div, linear_color_stop, linear_gradient, px, rems,
};
use irori_ui::components::BrandMark;
use irori_ui::i18n::t;
use irori_ui::motion::STANDARD;

use super::rows::QuickAccessory;
use super::{QuickRow, QuickTab};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::{BigPictureView, Colors, Overlay, clock_text};

/// Width of the Quick Access drawer, in rem.
const SHEET_W: f32 = 28.5;

impl BigPictureView {
    fn render_quick_row(
        &self,
        row_ix: usize,
        row: QuickRow,
        focused: bool,
        c: Colors,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if row == QuickRow::MediaPlayPause {
            return self.render_quick_media_transport(row_ix, focused, c, is_dark, cx);
        }
        let spec = self.quick_row_spec(&row, cx);
        let accent = if spec.danger { c.danger } else { c.primary };
        let hover_bg = if spec.danger {
            c.danger.opacity(0.14)
        } else {
            c.foreground.opacity(if is_dark { 0.08 } else { 0.06 })
        };
        let is_volume = row == QuickRow::MediaVolume;
        let click_row = row.clone();
        let door_summary: Option<(SharedString, bool)> = match &spec.accessory {
            QuickAccessory::DoorValue { value, active } => Some((value.clone(), *active)),
            _ => None,
        };
        let is_door = door_summary.is_some();

        let accessory_el: Option<AnyElement> = match spec.accessory {
            QuickAccessory::None => None,
            QuickAccessory::Chevron => Some(
                Icon::new(IconName::ChevronRight)
                    .small()
                    .text_color(if focused {
                        c.primary
                    } else {
                        c.muted_foreground.opacity(0.65)
                    })
                    .into_any_element(),
            ),
            QuickAccessory::Toggle(on) => {
                let label = t(if on {
                    "bigpicture.toggle.on"
                } else {
                    "bigpicture.toggle.off"
                });
                Some(
                    div()
                        .flex_shrink_0()
                        .px_2p5()
                        .py_0p5()
                        .rounded_full()
                        .text_xs()
                        .font_bold()
                        .map(|d| {
                            if on {
                                d.bg(c.primary).text_color(c.primary_foreground)
                            } else {
                                d.bg(c.foreground.opacity(if is_dark { 0.10 } else { 0.08 }))
                                    .text_color(c.muted_foreground)
                            }
                        })
                        .child(label)
                        .into_any_element(),
                )
            }
            QuickAccessory::Stepper(val) => {
                let prev_row = row.clone();
                let next_row = row.clone();
                let prev_id = SharedString::from(format!("{}-prev", spec.id));
                let next_id = SharedString::from(format!("{}-next", spec.id));
                Some(
                    h_flex()
                        .flex_shrink_0()
                        .max_w(rems(11.5))
                        .px_1()
                        .py_0p5()
                        .gap_0p5()
                        .items_center()
                        .rounded(rems(0.45))
                        .bg(if focused {
                            c.primary.opacity(if is_dark { 0.24 } else { 0.18 })
                        } else {
                            c.foreground.opacity(if is_dark { 0.08 } else { 0.06 })
                        })
                        .child(
                            div()
                                .id(prev_id)
                                .px_1()
                                .py_0p5()
                                .rounded(rems(0.3))
                                .cursor_pointer()
                                .hover(|s| s.bg(c.foreground.opacity(0.12)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.overlay = Some(Overlay::Menu { ix: row_ix });
                                    this.change_quick_row(prev_row.clone(), -1, window, cx);
                                    this.focus.focus(window, cx);
                                }))
                                .child(Icon::new(IconName::ChevronLeft).xsmall().text_color(
                                    if focused {
                                        c.primary
                                    } else {
                                        c.muted_foreground.opacity(0.7)
                                    },
                                )),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .px_0p5()
                                .truncate()
                                .text_xs()
                                .font_semibold()
                                .text_color(if focused {
                                    c.foreground
                                } else {
                                    c.foreground.opacity(0.88)
                                })
                                .child(val),
                        )
                        .child(
                            div()
                                .id(next_id)
                                .px_1()
                                .py_0p5()
                                .rounded(rems(0.3))
                                .cursor_pointer()
                                .hover(|s| s.bg(c.foreground.opacity(0.12)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.overlay = Some(Overlay::Menu { ix: row_ix });
                                    this.change_quick_row(next_row.clone(), 1, window, cx);
                                    this.focus.focus(window, cx);
                                }))
                                .child(Icon::new(IconName::ChevronRight).xsmall().text_color(
                                    if focused {
                                        c.primary
                                    } else {
                                        c.muted_foreground.opacity(0.7)
                                    },
                                )),
                        )
                        .into_any_element(),
                )
            }
            QuickAccessory::DoorValue { .. } => Some(
                h_flex()
                    .flex_shrink_0()
                    .gap_1p5()
                    .items_center()
                    .when(focused, |d| {
                        let kind = active_kind(cx);
                        d.child(glyph(GamepadInput::Confirm, kind, c, cx)).child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(c.primary)
                                .child(t("bigpicture.quick.perf_open")),
                        )
                    })
                    .child(
                        Icon::new(IconName::ChevronRight)
                            .small()
                            .text_color(if focused {
                                c.primary
                            } else {
                                c.muted_foreground.opacity(0.6)
                            }),
                    )
                    .into_any_element(),
            ),
            QuickAccessory::VolumeBar(pct) => {
                let fill_w = (4.8 * (pct as f32 / 100.0)).clamp(0.0, 4.8);
                Some(
                    h_flex()
                        .flex_shrink_0()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .w(rems(4.8))
                                .h(rems(0.4))
                                .rounded_full()
                                .overflow_hidden()
                                .bg(c.foreground.opacity(0.14))
                                .child(div().h_full().w(rems(fill_w)).rounded_full().bg(c.primary)),
                        )
                        .child(
                            div()
                                .w(rems(2.5))
                                .text_xs()
                                .font_semibold()
                                .text_color(c.foreground.opacity(0.88))
                                .child(format!("{pct}%")),
                        )
                        .into_any_element(),
                )
            }
        };

        let label_block: AnyElement =
            match door_summary {
                Some((summary, active)) => {
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(div().truncate().line_height(rems(1.2)).child(spec.label))
                        .child(
                            h_flex()
                                .min_w_0()
                                .gap_1p5()
                                .items_center()
                                .child(div().flex_shrink_0().size_1p5().rounded_full().bg(
                                    if active {
                                        c.primary
                                    } else {
                                        c.muted_foreground.opacity(0.45)
                                    },
                                ))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .font_normal()
                                        .text_color(if active {
                                            c.foreground.opacity(0.76)
                                        } else {
                                            c.muted_foreground
                                        })
                                        .child(summary),
                                ),
                        )
                        .into_any_element()
                }
                None => div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(spec.label)
                    .into_any_element(),
            };

        h_flex()
            .id(spec.id)
            .role(Role::MenuItem)
            .aria_selected(focused)
            .w_full()
            .h(rems(if is_door { 3.55 } else { 3.05 }))
            .px_3()
            .gap_2p5()
            .items_center()
            .rounded(rems(0.7))
            .border_1()
            .cursor_pointer()
            .text_base()
            .map(|d| {
                if focused {
                    d.bg(accent.opacity(if is_dark { 0.22 } else { 0.15 }))
                        .border_color(accent.opacity(0.88))
                        .text_color(if spec.danger { c.danger } else { c.foreground })
                        .font_semibold()
                } else {
                    d.border_color(gpui_kit::transparent_black())
                        .text_color(if spec.danger {
                            c.danger.opacity(0.92)
                        } else {
                            c.foreground.opacity(0.88)
                        })
                        .hover(move |s| s.bg(hover_bg))
                }
            })
            .when(is_volume, |d| {
                d.on_scroll_wheel(|e: &ScrollWheelEvent, window, cx| {
                    let dy = f32::from(e.delta.pixel_delta(window.line_height()).y);
                    if dy.abs() < 0.01 {
                        return;
                    }
                    cx.stop_propagation();
                    let step = if dy > 0.0 { 5 } else { -5 };
                    let b = irori_ui::backend(cx);
                    irori_ui::run(cx, async move { b.now_playing_step_volume(step).await })
                        .detach();
                })
            })
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if matches!(this.overlay, Some(Overlay::Menu { ix: cur }) if cur != row_ix) {
                    this.overlay = Some(Overlay::Menu { ix: row_ix });
                    cx.notify();
                }
            }))
            .child(
                Icon::new(if spec.loading {
                    IconName::LoaderCircle
                } else {
                    spec.icon
                })
                .small()
                .text_color(if spec.danger {
                    c.danger
                } else if focused {
                    c.primary
                } else {
                    c.muted_foreground
                }),
            )
            .child(label_block)
            .when_some(accessory_el, |d, acc| d.child(acc))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.overlay = Some(Overlay::Menu { ix: row_ix });
                this.activate_quick_row(click_row.clone(), window, cx);
                this.focus.focus(window, cx);
            }))
            .into_any_element()
    }

    pub(crate) fn render_quick_access(
        &self,
        ix: usize,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let kind = active_kind(cx);
        let rows = self.quick_rows(cx);
        let ix = ix.min(rows.len().saturating_sub(1));
        let running = irori_ui::backend(cx).running_games();

        let tab_rail = h_flex()
            .id("bp-qa-tabs")
            .role(Role::TabList)
            .w_full()
            .p_1()
            .gap_1()
            .items_center()
            .rounded(rems(0.8))
            .bg(c.background.opacity(if is_dark { 0.44 } else { 0.30 }))
            .border_1()
            .border_color(c.foreground.opacity(0.08))
            .child(
                div()
                    .px_1()
                    .flex_shrink_0()
                    .child(glyph(GamepadInput::PrevPage, kind, c, cx)),
            )
            .children(QuickTab::ALL.into_iter().map(|tab| {
                let active = self.quick_tab == tab;
                h_flex()
                    .id(SharedString::from(format!("bp-qa-tab-{tab:?}")))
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
                            d.text_color(c.muted_foreground).hover(|s| {
                                s.bg(c.foreground.opacity(0.08)).text_color(c.foreground)
                            })
                        }
                    })
                    .child(Icon::new(tab.icon()).small())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_quick_access(tab, cx);
                        this.focus.focus(window, cx);
                    }))
            }))
            .child(
                div()
                    .px_1()
                    .flex_shrink_0()
                    .child(glyph(GamepadInput::NextPage, kind, c, cx)),
            );

        let pinned_running = (self.quick_tab != QuickTab::Menu)
            .then(|| running.first().cloned())
            .flatten()
            .map(|game_id| {
                let title = self
                    .find_game(&game_id)
                    .map(|g| g.title.clone())
                    .unwrap_or_else(|| game_id.app_name.to_string());
                let resume_id = game_id.clone();
                let stop_id = game_id;
                h_flex()
                    .id("bp-qa-running")
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .items_center()
                    .rounded(rems(0.8))
                    .bg(c.primary.opacity(if is_dark { 0.16 } else { 0.10 }))
                    .border_1()
                    .border_color(c.primary.opacity(0.45))
                    .child(
                        div()
                            .w(rems(0.5))
                            .h(rems(0.5))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(c.primary),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_semibold()
                            .child(title),
                    )
                    .child(
                        h_flex()
                            .id("bp-qa-running-resume")
                            .flex_shrink_0()
                            .px_2p5()
                            .h(rems(1.85))
                            .items_center()
                            .rounded_full()
                            .bg(c.primary)
                            .text_color(c.primary_foreground)
                            .cursor_pointer()
                            .text_xs()
                            .font_bold()
                            .child(t("bigpicture.action.resume"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.overlay = None;
                                this.resume_running_game(resume_id.clone(), window, cx);
                            })),
                    )
                    .child(
                        h_flex()
                            .id("bp-qa-running-stop")
                            .flex_shrink_0()
                            .px_2()
                            .h(rems(1.85))
                            .items_center()
                            .rounded_full()
                            .bg(c.danger.opacity(0.18))
                            .border_1()
                            .border_color(c.danger.opacity(0.5))
                            .text_color(c.danger)
                            .cursor_pointer()
                            .child(Icon::new(IconName::Square).xsmall())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.overlay = None;
                                this.stop_running_game(stop_id.clone(), window, cx);
                            })),
                    )
            });

        let media_card = (self.quick_tab == QuickTab::Audio)
            .then(|| self.render_quick_media_card(c, is_dark, cx))
            .flatten();

        let controller_cards = (self.quick_tab == QuickTab::Controllers)
            .then(|| self.render_quick_controller_cards(c, cx));

        let divider = || {
            div()
                .w_full()
                .h(px(1.0))
                .my_1()
                .bg(c.foreground.opacity(if is_dark { 0.09 } else { 0.11 }))
                .into_any_element()
        };

        let mut row_els: Vec<AnyElement> = Vec::with_capacity(rows.len() + 2);
        let mut pinned_footer: Option<AnyElement> = None;
        let mut prev_group: Option<u8> = None;
        for (i, row) in rows.into_iter().enumerate() {
            // Pin Power at the bottom of the Menu drawer so it never scrolls out of reach.
            if self.quick_tab == QuickTab::Menu && row == QuickRow::OpenPower {
                pinned_footer = Some(self.render_quick_row(i, row, i == ix, c, is_dark, cx));
                continue;
            }
            let group = match (self.quick_tab, &row) {
                (QuickTab::Menu, QuickRow::Menu(_)) => 1,
                (QuickTab::Menu, QuickRow::OfflineMode | QuickRow::RefreshLibrary) => 2,
                (
                    QuickTab::Audio,
                    QuickRow::AudioOutput | QuickRow::AudioNavSounds | QuickRow::AudioStartupIntro,
                ) => 1,
                (QuickTab::Controllers, QuickRow::DisconnectController(_, _)) => 1,
                _ => 0,
            };
            if prev_group.is_some_and(|pg| pg != group) {
                row_els.push(divider());
            }
            prev_group = Some(group);
            row_els.push(self.render_quick_row(i, row, i == ix, c, is_dark, cx));
        }

        let width = SHEET_W.min(m.width * 0.9);
        let inset = 0.9_f32;
        let offline = !irori_ui::backend(cx).is_online() || irori_ui::backend(cx).working_offline();
        // High-opacity frosted glass prevents topbar text and covers from bleeding through.
        let glass_bg = if irori_ui::theme::reduce_transparency(cx) {
            c.popover
        } else {
            c.popover.opacity(if is_dark { 0.92 } else { 0.97 })
        };
        let glass_rim = c.foreground.opacity(if is_dark { 0.14 } else { 0.16 });
        let sheen = (!irori_ui::theme::reduce_transparency(cx)).then(|| {
            div()
                .absolute()
                .inset_0()
                .rounded(rems(1.25))
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(c.foreground.opacity(if is_dark { 0.04 } else { 0.10 }), 0.0),
                    linear_color_stop(c.background.opacity(0.06), 1.0),
                ))
        });

        let header_right = Self::downloads_summary(cx)
            .map(|dl| {
                div()
                    .max_w(rems(9.5))
                    .min_w_0()
                    .truncate()
                    .px_2p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(c.primary.opacity(0.18))
                    .text_xs()
                    .font_semibold()
                    .text_color(c.foreground)
                    .child(dl)
                    .into_any_element()
            })
            .unwrap_or_else(|| {
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(c.muted_foreground)
                    .child(clock_text())
                    .into_any_element()
            });

        let top_offset = m.top_bar + 0.35;
        let max_height = (m.height - top_offset - 3.6).max(18.0);

        v_flex()
            .id("bp-menu")
            .role(Role::Dialog)
            .aria_label(self.quick_tab.label())
            .absolute()
            .top(rems(top_offset))
            .max_h(rems(max_height))
            .w(rems(width))
            .p_5()
            .gap_3()
            .rounded(rems(1.25))
            .overflow_hidden()
            .bg(glass_bg)
            .border_1()
            .border_color(glass_rim)
            .shadow_2xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .when_some(sheen, |d, el| d.child(el))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(BrandMark::new(rems(1.35)))
                            .child(
                                div()
                                    .text_xl()
                                    .font_bold()
                                    .text_color(c.foreground)
                                    .child(self.quick_tab.label()),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .when(offline, |d| {
                                d.child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(c.danger.opacity(0.18))
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(c.danger)
                                        .child(t("bigpicture.status.offline")),
                                )
                            })
                            .child(header_right),
                    ),
            )
            .when_some(pinned_running, |d, card| d.child(card))
            .child(tab_rail)
            .when(self.quick_tab == QuickTab::Performance, |d| {
                d.child(
                    div()
                        .px_1()
                        .text_xs()
                        .text_color(c.muted_foreground)
                        .child(t("bigpicture.quick.perf_hint")),
                )
            })
            .when_some(media_card, |d, card| d.child(card))
            .when_some(controller_cards, |d, cards| d.child(cards))
            .child(
                v_flex()
                    .id("bp-qa-rows")
                    .flex_shrink_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_1()
                    .children(row_els),
            )
            .when_some(pinned_footer, |d, footer| {
                d.child(v_flex().w_full().gap_1p5().child(divider()).child(footer))
            })
            .with_animation(
                "bp-menu-in",
                Animation::new(STANDARD).with_easing(gpui_kit::ease_out_quint()),
                move |el, t| el.right(rems(inset - (width + inset) * (1.0 - t))),
            )
            .into_any_element()
    }
}
