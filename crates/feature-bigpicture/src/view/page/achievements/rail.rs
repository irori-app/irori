//! Inline 10-foot Achievements tab (`HeroTab::Achievements`) combining
//! completion %, interactive rarity tier filter pills, recently unlocked card,
//! and the virtualized Achievements list inside the Hero Game Page.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::Achievement;
use irori_core::util::parse_rfc3339;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use super::super::PageLayout;
use super::super::preview::{AchIconStyle, ach_icon_box, rail_bg as page_rail_bg, trunc};
use super::cache::RarityTier;
use crate::layout::Metrics;
use crate::text;
use crate::view::row_helpers::{bp_h_box, bp_muted_xs, bp_subtext, bp_tag, bp_v_box};
use crate::view::tab_rail::{bp_progress_bar, bp_section_cap};
use crate::view::{AchFocus, BigPictureView, Colors, HeroZone};
use irori_ui::gamepad::GamepadInput;

impl BigPictureView {
    fn recent_card(
        &self,
        ach: &Achievement,
        c: Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let icon_px = physical_width(rems(2.3), window);
        let img = (!ach.image_unlocked.is_empty())
            .then(|| art_img(&ach.image_unlocked, icon_px, true, cx))
            .flatten();
        let when = ach.unlock_time().and_then(text::last_played);
        v_flex()
            .w_full()
            .gap_1p5()
            .pt_2()
            .border_t_1()
            .border_color(c.foreground.opacity(0.08))
            .child(bp_muted_xs(t("bigpicture.ach.recently_unlocked"), c).font_bold())
            .child(
                bp_h_box(0.65, c.foreground.opacity(0.05), c.foreground.opacity(0.08))
                    .min_w_0()
                    .p_2()
                    .gap_2()
                    .child(ach_icon_box(
                        img,
                        &self.image_cache,
                        AchIconStyle::trophy(2.3, None, c),
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                trunc(ach.name.clone())
                                    .text_xs()
                                    .font_bold()
                                    .text_color(c.foreground),
                            )
                            .when_some(when, |d, w| {
                                d.child(bp_subtext(w, c.muted_foreground).text_size(rems(0.68)))
                            }),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn achievements_input(&mut self, input: GamepadInput, cx: &mut Context<Self>) {
        let Some(page) = self.page.as_mut() else {
            return;
        };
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
                        if ix == 0 {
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

    fn render_rarity_rows(
        &self,
        counts: [(RarityTier, usize, usize); 4],
        partial: bool,
        ach_rarity: Option<RarityTier>,
        focused_ix: Option<usize>,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        counts
            .into_iter()
            .enumerate()
            .map(|(ix, (tier, u, tot))| {
                let selected = ach_rarity == Some(tier);
                let focused = focused_ix == Some(ix);
                let accent = tier.color(c);
                let (bg, bd) = if focused {
                    (accent.opacity(0.22), c.primary)
                } else if selected {
                    (accent.opacity(0.18), accent.opacity(0.70))
                } else {
                    (c.foreground.opacity(0.04), gpui_kit::transparent_black())
                };
                bp_h_box(0.6, bg, bd)
                    .id(("bp-ach-rarity", ix))
                    .role(Role::Button)
                    .aria_selected(selected)
                    .px_2p5()
                    .py_1p5()
                    .gap_2()
                    .justify_between()
                    .border_2()
                    .cursor_pointer()
                    .when(!focused && !selected, |d| {
                        d.hover(|s| s.bg(c.foreground.opacity(0.08)))
                    })
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::Trophy).xsmall().text_color(accent))
                            .child(bp_tag(tier.label(), accent.opacity(0.18), accent).font_bold()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_bold()
                            .text_color(if selected {
                                c.foreground
                            } else {
                                c.muted_foreground
                            })
                            .child(if partial {
                                u.to_string()
                            } else {
                                format!("{u} / {tot}")
                            }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(p) = this.page.as_mut() {
                            p.zone = HeroZone::TabContent;
                            p.ach_rail_ix = ix;
                            let next = (p.ach_rarity != Some(tier)).then_some(tier);
                            p.set_ach_rarity(next);
                        }
                        this.focus.focus(window, cx);
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect()
    }

    pub(in crate::view::page) fn render_achievements_inline(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_full = self
            .page
            .as_ref()
            .and_then(|p| p.extras.achievement_list.as_deref())
            .is_some_and(|l| !l.is_empty());
        if !has_full {
            let cached = self
                .page
                .as_ref()
                .and_then(|p| p.extras.achievements.clone());
            return div()
                .id("bp-hero-ach-inline")
                .w_full()
                .child(self.render_summary_achievements(cached.as_ref(), c, window, cx))
                .into_any_element();
        }

        let (partial, total, unlocked_count, counts, ach_rarity, focused_rail_ix, latest_unlock) = {
            let Some(page) = self.page.as_mut() else {
                return div().into_any_element();
            };
            page.sync_ach_cache();
            let latest: Option<Achievement> =
                page.extras.achievement_list.as_deref().and_then(|full| {
                    full.iter()
                        .filter(|a| a.is_unlocked())
                        .max_by_key(|a| a.unlock_time().and_then(parse_rfc3339).unwrap_or(i64::MIN))
                        .cloned()
                });
            let focused_ix = (self.overlay.is_none()
                && page.zone == HeroZone::TabContent
                && page.ach_focus == AchFocus::Rail)
                .then_some(page.ach_rail_ix);
            (
                page.extras
                    .achievement_list
                    .as_ref()
                    .is_some_and(|list| Achievement::partial_list(list)),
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
            format!("{}%", (fraction * 100.0).round() as u32)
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
        let rarity_rows =
            self.render_rarity_rows(counts, partial, ach_rarity, focused_rail_ix, c, cx);
        let recent_card = latest_unlock
            .as_ref()
            .map(|ach| self.recent_card(ach, c, window, cx));
        let right_content = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .overflow_hidden()
            .child(self.render_achievements_tab(c, window, cx));

        match PageLayout::of(m.width) {
            PageLayout::Wide => {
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
            PageLayout::Narrow => v_flex()
                .id("bp-hero-ach-inline")
                .flex_1()
                .min_h_0()
                .size_full()
                .gap_3()
                .child(
                    h_flex()
                        .w_full()
                        .flex_shrink_0()
                        .flex_wrap()
                        .gap_1p5()
                        .children(rarity_rows),
                )
                .child(div().flex_1().min_h_0().w_full().child(right_content))
                .into_any_element(),
        }
    }
}
