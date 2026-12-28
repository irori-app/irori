//! Full-screen 10-foot Achievements view (`PageView::Achievements`) combining
//! the frosted left rail (game cover, completion %, interactive rarity tier
//! filter pills, recently unlocked card) with the virtualized Achievements
//! list, set headings, sort bar, and hardcore/points badges.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::util::parse_rfc3339;
use irori_core::{Achievement, GameInfo};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use super::super::SUBVIEW_MAX_W;
use super::super::preview::{
    AchIconStyle, ach_icon_box, rail_bg as page_rail_bg, rail_game_card, split_subview, trunc,
};
use super::cache::RarityTier;
use crate::layout::Metrics;
use crate::text;
use crate::view::row_helpers::{bp_h_box, bp_muted_xs, bp_subtext, bp_tag, bp_v_box};
use crate::view::tab_rail::{bp_progress_bar, bp_section_cap};
use crate::view::{AchFocus, BigPictureView, Colors, PageView};
use irori_ui::gamepad::GamepadInput;

impl BigPictureView {
    fn recent_card(
        &self,
        ach: &Achievement,
        c: Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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
    }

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
                GamepadInput::Up => page.ach_rail_ix = page.ach_rail_ix.saturating_sub(1),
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
                    if input == GamepadInput::Left {
                        page.ach_focus = AchFocus::Rail;
                    }
                    cx.notify();
                    return;
                }
                let ix = page.ach_ix.min(len - 1);
                match input {
                    GamepadInput::Left => page.ach_focus = AchFocus::Rail,
                    GamepadInput::Up | GamepadInput::Down => {
                        page.ach_ix = if input == GamepadInput::Up {
                            ix.saturating_sub(1)
                        } else {
                            (ix + 1).min(len - 1)
                        };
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

        let (
            partial,
            total,
            unlocked_count,
            counts,
            ach_rarity,
            ach_focus,
            ach_rail_ix,
            latest_unlock,
        ) = {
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
                page.extras
                    .achievement_list
                    .as_ref()
                    .is_some_and(|list| Achievement::partial_list(list)),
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
        let pct_str: SharedString = if partial {
            unlocked_count.to_string()
        } else {
            format!("{}%", (fraction * 100.0).round() as u32)
        }
        .into();
        let rail_bg = page_rail_bg(c, 0.72, 0.90, cx);
        let active_overlay = self.overlay.is_some();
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

        let rarity_rows: Vec<AnyElement> = counts
            .into_iter()
            .enumerate()
            .map(|(ix, (tier, u, tot))| {
                let selected = ach_rarity == Some(tier);
                let focused = !active_overlay && ach_focus == AchFocus::Rail && ach_rail_ix == ix;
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
                            p.ach_rail_ix = ix;
                            let next = (p.ach_rarity != Some(tier)).then_some(tier);
                            p.set_ach_rarity(next);
                        }
                        this.focus.focus(window, cx);
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();

        let recent_card = latest_unlock
            .as_ref()
            .map(|ach| self.recent_card(ach, c, window, cx));

        let left_rail = bp_v_box(1.05, rail_bg, c.foreground.opacity(0.11))
            .w(rems(19.5))
            .flex_shrink_0()
            .h_full()
            .p_4()
            .gap_3p5()
            .shadow_xl()
            .overflow_hidden()
            .child(rail_game_card(
                game,
                "bigpicture.page.tab.achievements",
                3.0,
                None,
                c,
            ))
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
            .when_some(recent_card, |d, card| d.child(card))
            .into_any_element();

        let right_content = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(self.render_achievements_tab(c, window, cx))
            .into_any_element();

        split_subview(m, SUBVIEW_MAX_W, left_rail, None, right_content)
    }
}
