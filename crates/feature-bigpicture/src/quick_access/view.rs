//! Rendering for the unified 4-tab Right Quick Access sidebar (Menu,
//! Performance, Audio, Controllers) with frosted glass surface, two-column
//! console rows, integrated media transport + volume bar, and pinned Power footer.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, div,
    linear_color_stop, linear_gradient, rems,
};
use irori_ui::components::BrandMark;
use irori_ui::i18n::t;
use irori_ui::motion::STANDARD;

use super::rows::QuickAccessory;
use super::{QuickRow, QuickTab};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::row_helpers::{
    bp_chip, bp_divider, bp_dot, bp_h_box, bp_muted_xs, bp_selectable_style,
    bp_step_media_volume_wheel, bp_stepper_chip, bp_subtext, bp_tint, bp_title, bp_toggle_pill,
    bp_trunc, bp_v_box,
};
use crate::view::tab_rail::{bp_modal_surface, bp_pill, bp_progress_bar};
use crate::view::{BigPictureView, Colors, Overlay, clock_text};

/// Width of the Quick Access drawer, in rem.
const SHEET_W: f32 = 28.5;

impl BigPictureView {
    pub(super) fn hover_quick_row(&mut self, row_ix: usize, cx: &mut Context<Self>) {
        if matches!(self.overlay, Some(Overlay::Menu { ix: cur }) if cur != row_ix) {
            self.overlay = Some(Overlay::Menu { ix: row_ix });
            cx.notify();
        }
    }

    fn render_quick_row(
        &self,
        row_ix: usize,
        row: QuickRow,
        focused: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if row == QuickRow::MediaPlayPause {
            return self.render_quick_media_transport(row_ix, focused, c, cx);
        }
        let spec = self.quick_row_spec(&row, cx);
        let is_volume = row == QuickRow::MediaVolume;
        let click_row = row.clone();
        let door_summary = match &spec.accessory {
            QuickAccessory::DoorValue { value, active } => Some((value.clone(), *active)),
            _ => None,
        };
        let is_door = door_summary.is_some();
        let chevron = |dim: f32| {
            Icon::new(IconName::ChevronRight)
                .small()
                .text_color(if focused {
                    c.primary
                } else {
                    c.muted_foreground.opacity(dim)
                })
        };

        let accessory_el: Option<AnyElement> = match spec.accessory {
            QuickAccessory::None => None,
            QuickAccessory::Chevron => Some(chevron(0.65).into_any_element()),
            QuickAccessory::Toggle(on) => Some(bp_toggle_pill(on, c).into_any_element()),
            QuickAccessory::Stepper(val) => {
                Some(bp_stepper_chip(val, focused, c).into_any_element())
            }
            QuickAccessory::DoorValue { .. } => Some(
                h_flex()
                    .flex_shrink_0()
                    .gap_1p5()
                    .items_center()
                    .when(focused, |d| {
                        d.child(glyph(GamepadInput::Confirm, active_kind(cx), c, cx))
                            .child(
                                bp_subtext(t("bigpicture.quick.perf_open"), c.primary)
                                    .font_semibold(),
                            )
                    })
                    .child(chevron(0.6))
                    .into_any_element(),
            ),
            QuickAccessory::VolumeBar(pct) => Some(
                h_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .items_center()
                    .child(div().w(rems(4.8)).child(bp_progress_bar(
                        pct as f32 / 100.0,
                        0.4,
                        c.primary,
                        c,
                    )))
                    .child(
                        div()
                            .w(rems(2.5))
                            .text_xs()
                            .font_semibold()
                            .text_color(c.foreground.opacity(0.88))
                            .child(format!("{pct}%")),
                    )
                    .into_any_element(),
            ),
        };

        let label_block: AnyElement = match door_summary {
            Some((summary, active)) => {
                let (dot_bg, sub_fg) = if active {
                    (c.primary, c.foreground.opacity(0.76))
                } else {
                    (c.muted_foreground.opacity(0.45), c.muted_foreground)
                };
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
                            .child(bp_dot(0.375, dot_bg))
                            .child(bp_subtext(summary, sub_fg).font_normal()),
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

        let base = h_flex()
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
            .text_base();

        let icon_fg = if spec.danger {
            c.danger
        } else if focused {
            c.primary
        } else {
            c.muted_foreground
        };

        bp_selectable_style(base, focused, spec.danger, c)
            .when(is_volume, |d| d.on_scroll_wheel(bp_step_media_volume_wheel))
            .on_mouse_move(cx.listener(move |this, _, _, cx| this.hover_quick_row(row_ix, cx)))
            .child(
                Icon::new(if spec.loading {
                    IconName::LoaderCircle
                } else {
                    spec.icon
                })
                .small()
                .text_color(icon_fg),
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
        let kind = active_kind(cx);
        let rows = self.quick_rows(cx);
        let ix = ix.min(rows.len().saturating_sub(1));
        let running = irori_ui::backend(cx).running_games();

        let (prev_g, next_g) = (
            glyph(GamepadInput::PrevPage, kind, c, cx),
            glyph(GamepadInput::NextPage, kind, c, cx),
        );
        let tab_rail = bp_h_box(
            0.8,
            bp_tint(c.background, c, 0.44, 0.30),
            c.foreground.opacity(0.08),
        )
        .id("bp-qa-tabs")
        .role(Role::TabList)
        .p_1()
        .gap_1()
        .child(div().px_1().flex_shrink_0().child(prev_g))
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
                        d.text_color(c.muted_foreground)
                            .hover(|s| s.bg(c.foreground.opacity(0.08)).text_color(c.foreground))
                    }
                })
                .child(Icon::new(tab.icon()).small())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_quick_access(tab, cx);
                    this.focus.focus(window, cx);
                }))
        }))
        .child(div().px_1().flex_shrink_0().child(next_g));

        let pinned_running = (self.quick_tab != QuickTab::Menu)
            .then(|| running.first().cloned())
            .flatten()
            .map(|game_id| {
                let title = self.game_title_or_id(&game_id);
                let (resume_id, stop_id) = (game_id.clone(), game_id);
                bp_h_box(
                    0.8,
                    bp_tint(c.primary, c, 0.16, 0.10),
                    c.primary.opacity(0.45),
                )
                .id("bp-qa-running")
                .px_3()
                .py_2()
                .gap_2()
                .child(bp_dot(0.5, c.primary))
                .child(bp_trunc(title.into(), c.foreground).font_semibold())
                .child(
                    bp_chip(
                        t("bigpicture.action.resume"),
                        c.primary,
                        c.primary_foreground,
                    )
                    .id("bp-qa-running-resume")
                    .flex()
                    .items_center()
                    .px_2p5()
                    .h(rems(1.85))
                    .cursor_pointer()
                    .font_bold()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.overlay = None;
                        this.resume_running_game(resume_id.clone(), window, cx);
                    })),
                )
                .child(
                    bp_h_box(999.0, c.danger.opacity(0.18), c.danger.opacity(0.5))
                        .id("bp-qa-running-stop")
                        .w_auto()
                        .flex_shrink_0()
                        .px_2()
                        .h(rems(1.85))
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
            .then(|| self.render_quick_media_card(c, cx))
            .flatten();
        let controller_cards = (self.quick_tab == QuickTab::Controllers)
            .then(|| self.render_quick_controller_cards(c, cx));

        let mut row_els: Vec<AnyElement> = Vec::with_capacity(rows.len() + 2);
        let mut pinned_footer: Option<AnyElement> = None;
        let mut prev_group: Option<u8> = None;
        for (i, row) in rows.into_iter().enumerate() {
            if self.quick_tab == QuickTab::Menu && row == QuickRow::OpenPower {
                pinned_footer = Some(self.render_quick_row(i, row, i == ix, c, cx));
                continue;
            }
            let group = row_group(self.quick_tab, &row);
            if prev_group.is_some_and(|pg| pg != group) {
                row_els.push(bp_divider(c));
            }
            prev_group = Some(group);
            row_els.push(self.render_quick_row(i, row, i == ix, c, cx));
        }

        let width = SHEET_W.min(m.width * 0.9);
        let inset = 0.9_f32;
        let b = irori_ui::backend(cx);
        let offline = !b.is_online() || b.working_offline();
        let glass_bg = bp_modal_surface(c, 0.92, 0.97, cx);
        let sheen = (!irori_ui::theme::reduce_transparency(cx)).then(|| {
            div()
                .absolute()
                .inset_0()
                .rounded(rems(1.25))
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(bp_tint(c.foreground, c, 0.04, 0.10), 0.0),
                    linear_color_stop(c.background.opacity(0.06), 1.0),
                ))
        });

        let header_right = Self::downloads_summary(cx).map_or_else(
            || {
                bp_muted_xs(clock_text(), c)
                    .text_sm()
                    .font_semibold()
                    .into_any_element()
            },
            |dl| {
                bp_chip(dl, c.primary.opacity(0.18), c.foreground)
                    .px_2p5()
                    .max_w(rems(9.5))
                    .min_w_0()
                    .truncate()
                    .into_any_element()
            },
        );

        let top_offset = m.top_bar + 0.35;
        let max_height = (m.height - top_offset - 3.6).max(18.0);

        bp_v_box(1.25, glass_bg, bp_tint(c.foreground, c, 0.14, 0.16))
            .id("bp-menu")
            .role(Role::Dialog)
            .aria_label(self.quick_tab.label())
            .absolute()
            .top(rems(top_offset))
            .max_h(rems(max_height))
            .w(rems(width))
            .p_5()
            .gap_3()
            .overflow_hidden()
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
                            .child(bp_title(self.quick_tab.label(), c).font_bold()),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .when(offline, |d| {
                                d.child(bp_pill(t("bigpicture.status.offline"), c.danger))
                            })
                            .child(header_right),
                    ),
            )
            .when_some(pinned_running, |d, card| d.child(card))
            .child(tab_rail)
            .when(self.quick_tab == QuickTab::Performance, |d| {
                d.child(bp_muted_xs(t("bigpicture.quick.perf_hint"), c).px_1())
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
                d.child(
                    v_flex()
                        .w_full()
                        .gap_1p5()
                        .child(bp_divider(c))
                        .child(footer),
                )
            })
            .with_animation(
                "bp-menu-in",
                Animation::new(STANDARD).with_easing(gpui_kit::ease_out_quint()),
                move |el, t| el.right(rems(inset - (width + inset) * (1.0 - t))),
            )
            .into_any_element()
    }
}

/// Which divided group of its tab `row` sits in.
fn row_group(tab: QuickTab, row: &QuickRow) -> u8 {
    match (tab, row) {
        (QuickTab::Menu, QuickRow::Menu(_)) => 1,
        (QuickTab::Menu, QuickRow::OfflineMode | QuickRow::RefreshLibrary) => 2,
        (
            QuickTab::Audio,
            QuickRow::AudioOutput
            | QuickRow::AudioNavSounds
            | QuickRow::AudioStartupIntro
            | QuickRow::AudioLaunchSplash,
        ) => 1,
        (QuickTab::Controllers, QuickRow::DisconnectController(_, _)) => 1,
        _ => 0,
    }
}
