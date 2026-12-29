//! Inline 10-foot Achievements tab (`HeroTab::Achievements`) combining
//! completion %, interactive rarity tier filter pills, recently unlocked card,
//! and the virtualized Achievements list inside the Hero Game Page.

use gpui_kit::InteractiveElement as _;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div,
    rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui_bigpicture::ach_summary;

use super::super::preview::rail_bg as page_rail_bg;
use super::cache::RarityTier;
use crate::layout::Metrics;
use crate::text;
use crate::view::row_helpers::{bp_muted_xs, bp_v_box};
use crate::view::tab_rail::{bp_progress_bar, bp_section_cap};
use crate::view::{AchFocus, BigPictureView, Colors, HeroZone};
use irori_ui::gamepad::GamepadInput;

impl BigPictureView {
    fn horizontal_tiers(m: Metrics) -> bool {
        m.width < 72. || m.area() < 24.
    }
    pub(crate) fn achievements_input(
        &mut self,
        input: GamepadInput,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let horizontal = Self::horizontal_tiers(self.metrics(window));
        let Some(page) = self.page.as_mut() else {
            return;
        };
        if !page.has_achievement_list() {
            if input == GamepadInput::Up {
                page.zone = HeroZone::TabBar;
                cx.notify();
            }
            return;
        }
        if matches!(input, GamepadInput::PrevTrigger | GamepadInput::NextTrigger) {
            let delta = if input == GamepadInput::NextTrigger {
                1
            } else {
                -1
            };
            let next = page.ach_filter.step_wrap(delta);
            page.set_ach_filter(next);
            cx.notify();
            return;
        }
        if input == GamepadInput::Search {
            page.cycle_ach_sort();
            cx.notify();
            return;
        }
        page.sync_ach_cache();
        let len = page.ach_cache.item_len();
        match page.ach_focus {
            AchFocus::Rail => match input {
                GamepadInput::Left if horizontal => {
                    page.ach_rail_ix = page.ach_rail_ix.saturating_sub(1)
                }
                GamepadInput::Right if horizontal => {
                    page.ach_rail_ix = (page.ach_rail_ix + 1).min(RarityTier::ALL.len() - 1)
                }
                GamepadInput::Down if horizontal => page.ach_focus = AchFocus::Grid,
                GamepadInput::Up if horizontal => page.zone = HeroZone::TabBar,
                GamepadInput::Up => {
                    if page.ach_rail_ix == 0 {
                        page.zone = HeroZone::TabBar;
                    } else {
                        page.ach_rail_ix = page.ach_rail_ix.saturating_sub(1);
                    }
                }
                GamepadInput::Down => {
                    page.ach_rail_ix = (page.ach_rail_ix + 1).min(RarityTier::ALL.len() - 1);
                }
                GamepadInput::Right if len > 0 => {
                    page.ach_focus = AchFocus::Grid;
                    page.ach_ix = page.ach_ix.min(len - 1);
                }
                GamepadInput::Confirm | GamepadInput::Alt => {
                    if let Some(&tier) = RarityTier::ALL.get(page.ach_rail_ix) {
                        let next = (page.ach_rarity != Some(tier)).then_some(tier);
                        page.set_ach_rarity(next);
                    }
                }
                _ => {}
            },
            AchFocus::Grid => {
                if len == 0 {
                    match input {
                        GamepadInput::Left => page.ach_focus = AchFocus::Rail,
                        GamepadInput::Up if horizontal => page.ach_focus = AchFocus::Rail,
                        GamepadInput::Up => page.zone = HeroZone::TabBar,
                        _ => {}
                    }
                    cx.notify();
                    return;
                }
                let ix = page.ach_ix.min(len - 1);
                match input {
                    GamepadInput::Left => page.ach_focus = AchFocus::Rail,
                    GamepadInput::Up => {
                        if ix == 0 && horizontal {
                            page.ach_focus = AchFocus::Rail;
                        } else if ix == 0 {
                            page.zone = HeroZone::TabBar;
                        } else {
                            page.ach_ix = ix.saturating_sub(1);
                            page.scroll_to_ach();
                        }
                    }
                    GamepadInput::Down => {
                        page.ach_ix = (ix + 1).min(len - 1);
                        page.scroll_to_ach();
                    }
                    GamepadInput::Confirm => {
                        if let Some(ach) = page.ach_cache.achievement_at(
                            ix,
                            page.extras.achievement_list.as_deref().map(Vec::as_slice),
                        ) && !ach.visible
                            && !ach.is_unlocked()
                            && !page.ach_revealed.remove(&ach.id)
                        {
                            page.ach_revealed.insert(ach.id.clone());
                        }
                    }
                    _ => {}
                }
            }
        }
        cx.notify();
    }

    pub(in crate::view::page) fn render_achievements_inline(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_full = self.page.as_ref().is_some_and(|p| p.has_achievement_list());
        if !has_full {
            if let Some(page) = self.page.as_ref()
                && let Some(request) = page.dock_request
                && !page.has_achievements()
            {
                use crate::view::DockRequest;
                let b = irori_ui::backend(cx);
                let key = match request {
                    DockRequest::Empty => "bigpicture.overlay.no_achievements",
                    _ if !b.is_online() || b.working_offline() => "bigpicture.status.offline",
                    DockRequest::Loading => "bigpicture.overlay.drawer.loading",
                    DockRequest::Finished => "bigpicture.overlay.drawer.no_achievements",
                };
                return irori_ui_bigpicture::ach_summary::notice(key, c);
            }
            let cached = self
                .page
                .as_ref()
                .and_then(|p| p.extras.achievements.as_ref());
            return div()
                .id("bp-hero-ach-inline")
                .w_full()
                .child(self.render_summary_achievements(cached, c, window, cx))
                .into_any_element();
        }

        let (partial, total, unlocked_count, counts, ach_rarity, focused_rail_ix, latest_unlock) = {
            let Some(page) = self.page.as_mut() else {
                return div().into_any_element();
            };
            page.sync_ach_cache();
            let latest = page
                .ach_cache
                .latest
                .and_then(|ix| page.extras.achievement_list.as_ref()?.get(ix))
                .cloned();
            let focused_ix = (self.overlay.is_none()
                && page.zone == HeroZone::TabContent
                && page.ach_focus == AchFocus::Rail)
                .then_some(page.ach_rail_ix);
            (
                page.ach_cache.partial,
                page.ach_cache.total_count,
                page.ach_cache.unlocked_count,
                page.ach_cache.rarity_counts,
                page.ach_rarity,
                focused_ix,
                latest,
            )
        };

        let fraction = (unlocked_count as f32 / total.max(1) as f32).clamp(0.0, 1.0);
        let pct_str: SharedString = if partial {
            unlocked_count.to_string()
        } else {
            irori_ui_bigpicture::ach_summary::percentage(unlocked_count, total)
        }
        .into();
        let rail_bg = page_rail_bg(c, 0.72, 0.90, cx);
        let last_when = latest_unlock
            .as_ref()
            .and_then(|a| a.unlock_time().and_then(text::last_played));
        let locked_count = total.saturating_sub(unlocked_count);
        let counts_str = if partial {
            t("bigpicture.ach.unlocked")
        } else {
            t_args(
                "bigpicture.ach.header_tag",
                &[
                    ("unlocked", &unlocked_count.to_string()),
                    ("total", &total.to_string()),
                    ("locked", &locked_count.to_string()),
                ],
            )
        };
        let progress_subtitle = match last_when {
            Some(when) => SharedString::from(format!("{counts_str} · {when}")),
            None => counts_str,
        };
        let horizontal = Self::horizontal_tiers(m);
        let rarity_rows = ach_summary::rarity_rows(
            counts,
            partial,
            ach_rarity,
            (focused_rail_ix, horizontal),
            c,
            |ix, tier| {
                Box::new(cx.listener(move |this, _, window, cx| {
                    if let Some(p) = this.page.as_mut() {
                        p.zone = HeroZone::TabContent;
                        p.ach_rail_ix = ix;
                        let next = (p.ach_rarity != Some(tier)).then_some(tier);
                        p.set_ach_rarity(next);
                    }
                    this.focus.focus(window, cx);
                    cx.notify();
                }))
            },
        );
        let extras = self
            .page
            .as_ref()
            .and_then(|p| ach_summary::points(&p.ach_cache, c));
        let recent_card = latest_unlock
            .as_ref()
            .filter(|_| !horizontal && m.area() > 29.)
            .map(|ach| ach_summary::recent_card(&self.image_cache, ach, c, window, cx));
        let right_content = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .overflow_hidden()
            .rounded(c.radius_lg)
            .bg(c.background.opacity(0.48))
            .p_1p5()
            .child(self.render_full_achievements(m.width < 85., c, window, cx));

        match horizontal {
            false => {
                let left_rail = bp_v_box(1.05, rail_bg, c.foreground.opacity(0.11))
                    .w(rems(18.5))
                    .flex_shrink_0()
                    .h_full()
                    .p_4()
                    .gap_3p5()
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .w_full()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_size(rems(2.0))
                                    .line_height(rems(2.2))
                                    .font_extrabold()
                                    .text_color(c.primary)
                                    .child(pct_str),
                            )
                            .child(bp_muted_xs(progress_subtitle, c).font_semibold())
                            .children(extras)
                            .when(!partial, |d| {
                                d.child(bp_progress_bar(fraction, 0.4, c.primary, c))
                            }),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap_1p5()
                            .child(bp_section_cap(
                                t("bigpicture.ach.filter_by_rarity"),
                                c.muted_foreground,
                            ))
                            .children(rarity_rows),
                    )
                    .when_some(recent_card, |d, card| d.child(card));
                h_flex()
                    .id("bp-hero-ach-inline")
                    .flex_1()
                    .min_h_0()
                    .size_full()
                    .gap_5()
                    .items_stretch()
                    .child(left_rail)
                    .child(right_content)
                    .into_any_element()
            }
            true => v_flex()
                .id("bp-hero-ach-inline")
                .flex_1()
                .min_h_0()
                .size_full()
                .gap_1p5()
                .children(extras)
                .child(
                    h_flex()
                        .w_full()
                        .flex_shrink_0()
                        .gap_1p5()
                        .rounded(c.radius)
                        .bg(c.background.opacity(0.68))
                        .children(rarity_rows),
                )
                .child(div().flex_1().min_h_0().w_full().child(right_content))
                .into_any_element(),
        }
    }
}
