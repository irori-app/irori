//! Full-screen 10-foot Achievements view (`PageView::Achievements`) combining
//! the frosted left rail (game cover, completion %, interactive rarity tier
//! filter pills, recently unlocked card) with the virtualized Achievements
//! list, set headings, sort bar, and hardcore/points badges.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, px,
    relative, rems,
};
use irori_core::util::parse_rfc3339;
use irori_core::{Achievement, GameInfo};
use irori_ui::components::{GameCover, StoreLogo, art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use super::super::preview::trunc;
use super::super::{PageLayout, SUBVIEW_MAX_W};
use super::cache::RarityTier;
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::text::{self, store_name};
use crate::view::{AchFocus, BigPictureView, Colors, PageView};

impl BigPictureView {
    pub(crate) fn achievements_input(
        &mut self,
        input: GamepadInput,
        _window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.page.as_mut() else {
            return;
        };
        if matches!(input, GamepadInput::PrevPage | GamepadInput::NextPage) {
            let delta = if input == GamepadInput::NextPage {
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
        if input == GamepadInput::Back {
            if page.ach_rarity.is_some() {
                page.set_ach_rarity(None);
            } else {
                page.view = PageView::Hero;
            }
            cx.notify();
            return;
        }
        page.sync_ach_cache();
        let len = page.ach_cache.item_len();
        match page.ach_focus {
            AchFocus::Rail => match input {
                GamepadInput::Up => {
                    page.ach_rail_ix = page.ach_rail_ix.saturating_sub(1);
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
                        let next = if page.ach_rarity == Some(tier) {
                            None
                        } else {
                            Some(tier)
                        };
                        page.set_ach_rarity(next);
                    }
                }
                _ => {}
            },
            AchFocus::Grid => {
                if len == 0 {
                    if input == GamepadInput::Left {
                        page.ach_focus = AchFocus::Rail;
                    }
                    cx.notify();
                    return;
                }
                let ix = page.ach_ix.min(len - 1);
                match input {
                    GamepadInput::Left => {
                        page.ach_focus = AchFocus::Rail;
                    }
                    GamepadInput::Up => {
                        page.ach_ix = ix.saturating_sub(1);
                        page.scroll_to_ach();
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
                        {
                            let key = ach.id.clone();
                            if !page.ach_revealed.remove(&key) {
                                page.ach_revealed.insert(key);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        cx.notify();
    }

    pub(in crate::view::page) fn render_achievements_view(
        &mut self,
        game: &Arc<GameInfo>,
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
                .size_full()
                .px(rems(m.gutter))
                .py_4()
                .child(
                    div()
                        .w_full()
                        .max_w(rems(58.0))
                        .mx_auto()
                        .child(self.render_summary_achievements(cached.as_ref(), c, window, cx)),
                )
                .into_any_element();
        }

        let (total, unlocked_count, counts, ach_rarity, ach_focus, ach_rail_ix, latest_unlock) = {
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
            (
                page.ach_cache.total_count,
                page.ach_cache.unlocked_count,
                page.ach_cache.rarity_counts,
                page.ach_rarity,
                page.ach_focus,
                page.ach_rail_ix,
                latest,
            )
        };

        let fraction = (unlocked_count as f32 / total.max(1) as f32).clamp(0.0, 1.0);
        let pct_str = SharedString::from(format!("{}%", (fraction * 100.0).round() as u32));
        let is_dark = c.background.l < 0.5;
        let reduce_t = irori_ui::theme::reduce_transparency(cx);
        let rail_bg = if reduce_t {
            c.popover
        } else {
            c.background.opacity(if is_dark { 0.72 } else { 0.90 })
        };
        let active_overlay = self.overlay.is_some();
        let last_when = latest_unlock
            .as_ref()
            .and_then(|a| a.unlock_time().and_then(text::last_played));

        let rail_game_card = h_flex()
            .w_full()
            .min_w_0()
            .p_2p5()
            .gap_3()
            .items_center()
            .rounded(rems(0.8))
            .bg(c.foreground.opacity(0.05))
            .border_1()
            .border_color(c.foreground.opacity(0.10))
            .child(
                div()
                    .flex_shrink_0()
                    .rounded(rems(0.55))
                    .overflow_hidden()
                    .border_2()
                    .border_color(c.primary.opacity(0.75))
                    .child(
                        GameCover::new(game.clone())
                            .width(rems(3.0))
                            .radius(px(6.0)),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        trunc(game.title.clone())
                            .text_sm()
                            .font_bold()
                            .text_color(c.foreground),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(c.muted_foreground)
                            .when_some(StoreLogo::of_runner(game.runner()), |d, logo| {
                                d.child(logo.icon().xsmall().text_color(c.muted_foreground))
                            })
                            .child(trunc(format!(
                                "{} · {}",
                                store_name(game.runner()),
                                t("bigpicture.page.tab.achievements")
                            ))),
                    ),
            );

        let locked_count = total.saturating_sub(unlocked_count);
        let progress_subtitle = {
            let counts_str = t_args(
                "bigpicture.ach.header_tag",
                &[
                    ("unlocked", &unlocked_count.to_string()),
                    ("total", &total.to_string()),
                    ("locked", &locked_count.to_string()),
                ],
            );
            match last_when {
                Some(when) => SharedString::from(format!("{counts_str} · {when}")),
                None => counts_str,
            }
        };

        let rarity_rows: Vec<AnyElement> = counts
            .into_iter()
            .enumerate()
            .map(|(ix, (tier, u, tot))| {
                let selected = ach_rarity == Some(tier);
                let focused = !active_overlay && ach_focus == AchFocus::Rail && ach_rail_ix == ix;
                let accent = tier.color(c);
                h_flex()
                    .id(("bp-ach-rarity", ix))
                    .role(Role::Button)
                    .aria_selected(selected)
                    .w_full()
                    .px_2p5()
                    .py_1p5()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .rounded(rems(0.6))
                    .border_2()
                    .cursor_pointer()
                    .map(|d| {
                        if focused {
                            d.bg(accent.opacity(0.22)).border_color(c.primary)
                        } else if selected {
                            d.bg(accent.opacity(0.18))
                                .border_color(accent.opacity(0.70))
                        } else {
                            d.bg(c.foreground.opacity(0.04))
                                .border_color(gpui_kit::transparent_black())
                                .hover(|s| s.bg(c.foreground.opacity(0.08)))
                        }
                    })
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::Trophy).xsmall().text_color(accent))
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(rems(0.4))
                                    .bg(accent.opacity(0.18))
                                    .text_xs()
                                    .font_bold()
                                    .text_color(accent)
                                    .child(tier.label()),
                            ),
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
                            .child(format!("{u} / {tot}")),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(p) = this.page.as_mut() {
                            p.ach_rail_ix = ix;
                            let next = if p.ach_rarity == Some(tier) {
                                None
                            } else {
                                Some(tier)
                            };
                            p.set_ach_rarity(next);
                        }
                        this.focus.focus(window, cx);
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();

        let recent_card = latest_unlock.as_ref().map(|ach| {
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
                .child(
                    div()
                        .text_xs()
                        .font_bold()
                        .text_color(c.muted_foreground)
                        .child(t("bigpicture.ach.recently_unlocked")),
                )
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .p_2()
                        .gap_2()
                        .items_center()
                        .rounded(rems(0.65))
                        .bg(c.foreground.opacity(0.05))
                        .border_1()
                        .border_color(c.foreground.opacity(0.08))
                        .child(
                            div()
                                .size(rems(2.3))
                                .flex_shrink_0()
                                .rounded(rems(0.45))
                                .overflow_hidden()
                                .bg(c.primary.opacity(0.16))
                                .map(|b| match img {
                                    Some(i) => b.child(
                                        i.image_cache(&self.image_cache)
                                            .size_full()
                                            .object_fit(ObjectFit::Cover),
                                    ),
                                    None => b.flex().items_center().justify_center().child(
                                        Icon::new(IconName::Trophy).xsmall().text_color(c.primary),
                                    ),
                                }),
                        )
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
                                    d.child(
                                        trunc(w)
                                            .text_size(rems(0.68))
                                            .text_color(c.muted_foreground),
                                    )
                                }),
                        ),
                )
        });

        let left_rail = v_flex()
            .w(rems(19.5))
            .flex_shrink_0()
            .h_full()
            .p_4()
            .gap_3p5()
            .rounded(rems(1.05))
            .bg(rail_bg)
            .border_1()
            .border_color(c.foreground.opacity(0.11))
            .shadow_xl()
            .overflow_hidden()
            .child(rail_game_card)
            .child(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(rems(2.1))
                            .line_height(rems(2.3))
                            .font_extrabold()
                            .text_color(c.primary)
                            .child(pct_str),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(c.muted_foreground)
                            .child(progress_subtitle),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(rems(0.4))
                            .rounded_full()
                            .bg(c.foreground.opacity(0.14))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(fraction))
                                    .rounded_full()
                                    .bg(c.primary),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_bold()
                            .text_color(c.muted_foreground)
                            .child(SharedString::from(
                                t("bigpicture.ach.filter_by_rarity").to_uppercase(),
                            )),
                    )
                    .children(rarity_rows),
            )
            .when_some(recent_card, |d, card| d.child(card));

        let right_content = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(self.render_achievements_tab(c, window, cx));

        let is_wide = PageLayout::of(m.width) != PageLayout::Narrow;
        let body = if is_wide {
            h_flex()
                .w_full()
                .max_w(rems(SUBVIEW_MAX_W))
                .mx_auto()
                .h_full()
                .gap_5()
                .items_start()
                .child(left_rail)
                .child(right_content)
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .h_full()
                .gap_4()
                .child(right_content)
                .into_any_element()
        };

        div()
            .size_full()
            .px(rems(m.gutter))
            .py_4()
            .overflow_hidden()
            .child(body)
            .into_any_element()
    }
}
