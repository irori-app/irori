//! Left visual installed-games rail for Big Picture's Mod Hub.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, div, rems,
    uniform_list,
};
use irori_core::GameInfo;
use irori_ui::components::{StoreLogo, art_img};
use irori_ui::i18n::t;

use super::{ModStoreFocus, ModStoreState};
use crate::gamepad::GamepadInput;
use crate::layout::Metrics;
use crate::nav_sound::Cue;
use crate::osk::OskState;
use crate::text::store_name;
use crate::theme::CoverShape;
use crate::view::glyphs::{active_kind, glyph};
use crate::view::{BigPictureView, Colors};

impl BigPictureView {
    pub(super) fn render_mod_games_rail(
        &self,
        ms: &ModStoreState,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let kind = active_kind(cx);
        let visible = ms.filtered_game_indices();
        let active_vis_ix = ms.game_ix.min(visible.len().saturating_sub(1));
        let rail_focused = ms.focus == ModStoreFocus::Games;

        let filter_chip = h_flex()
            .id("bp-mods-game-filter-btn")
            .role(Role::Button)
            .w_full()
            .h(rems(2.2))
            .px_2p5()
            .gap_1p5()
            .items_center()
            .rounded(rems(0.6))
            .border_1()
            .border_color(if ms.game_query.is_empty() {
                c.foreground.opacity(0.09)
            } else {
                c.primary.opacity(0.6)
            })
            .bg(if ms.game_query.is_empty() {
                c.foreground.opacity(if is_dark { 0.05 } else { 0.04 })
            } else {
                c.primary.opacity(0.18)
            })
            .cursor_pointer()
            .text_xs()
            .text_color(if ms.game_query.is_empty() {
                c.muted_foreground
            } else {
                c.foreground
            })
            .when(rail_focused, |d| {
                d.child(glyph(GamepadInput::Search, kind, c, cx))
            })
            .child(Icon::new(IconName::Search).xsmall())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(if ms.game_query.is_empty() {
                        t("bigpicture.mods.filter_games")
                    } else {
                        SharedString::from(format!("\"{}\"", ms.game_query))
                    }),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some(ms) = &mut this.mod_store {
                    ms.focus = ModStoreFocus::Games;
                    ms.osk_for_games = true;
                    ms.osk = Some(OskState::default());
                }
                this.emit_cue(Cue::KeyboardOpen, cx);
                this.focus.focus(window, cx);
                cx.notify();
            }));

        let visible_len = visible.len();
        let scroll_body: AnyElement = if visible.is_empty() {
            v_flex()
                .id("bp-mods-games-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .py_8()
                .px_3()
                .items_center()
                .gap_2()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(Icon::new(IconName::Gamepad2).large())
                .child(if ms.games.is_empty() {
                    t("bigpicture.mods.no_games")
                } else {
                    t("bigpicture.mods.no_matching_games")
                })
                .into_any_element()
        } else {
            let visible_rc = Rc::new(visible);
            uniform_list(
                "bp-mods-games-scroll",
                visible_len,
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    let Some(ms) = this.mod_store.as_ref() else {
                        return Vec::new();
                    };
                    range
                        .filter_map(|vis_ix| {
                            let real_ix = *visible_rc.get(vis_ix)?;
                            let game = ms.games.get(real_ix)?;
                            let is_selected = vis_ix == active_vis_ix;
                            let count = ms.mod_counts.get(&game.id()).copied().unwrap_or(0);
                            Some(
                                div()
                                    .w_full()
                                    .pb_1p5()
                                    .child(this.render_game_rail_row(
                                        game,
                                        vis_ix,
                                        is_selected,
                                        rail_focused,
                                        count,
                                        c,
                                        cx,
                                    ))
                                    .into_any_element(),
                            )
                        })
                        .collect()
                }),
            )
            .flex_1()
            .min_h_0()
            .w_full()
            .track_scroll(&ms.games_scroll.0)
            .into_any_element()
        };

        v_flex()
            .id("bp-mods-games-rail")
            .when(m.compact, |d| d.w_full())
            .when(!m.compact, |d| {
                d.w(rems(21.5))
                    .flex_shrink_0()
                    .border_r_1()
                    .border_color(c.foreground.opacity(0.08))
            })
            .h_full()
            .p_4()
            .gap_3()
            .bg(c.foreground.opacity(if is_dark { 0.025 } else { 0.02 }))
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
                            .child(Icon::new(IconName::Layers).small().text_color(c.primary))
                            .child(
                                div()
                                    .text_lg()
                                    .font_bold()
                                    .text_color(c.foreground)
                                    .child(t("bigpicture.mods.games_heading")),
                            ),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded(rems(0.45))
                            .bg(c.foreground.opacity(0.08))
                            .text_xs()
                            .font_semibold()
                            .text_color(c.muted_foreground)
                            .child(visible_len.to_string()),
                    ),
            )
            .child(filter_chip)
            .child(scroll_body)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_game_rail_row(
        &self,
        game: &GameInfo,
        vis_ix: usize,
        is_selected: bool,
        rail_focused: bool,
        mod_count: usize,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = c.background.l < 0.5;
        let active_cursor = is_selected && rail_focused;
        let active_passive = is_selected && !rail_focused;
        let cover = CoverShape::Portrait
            .art(game)
            .and_then(|url| art_img(url, 120, false, cx));
        let has_cover = cover.is_some();

        let (bg, border, title_fg, meta_fg) = if active_cursor {
            (
                c.primary,
                c.primary,
                c.primary_foreground,
                c.primary_foreground.opacity(0.78),
            )
        } else if active_passive {
            (
                c.primary.opacity(if is_dark { 0.18 } else { 0.13 }),
                c.primary.opacity(0.65),
                c.foreground,
                c.muted_foreground,
            )
        } else {
            (
                gpui_kit::transparent_black(),
                gpui_kit::transparent_black(),
                c.foreground.opacity(0.9),
                c.muted_foreground,
            )
        };

        h_flex()
            .id(SharedString::from(format!(
                "bp-mod-game-{}",
                game.id().key()
            )))
            .role(Role::MenuItem)
            .aria_selected(is_selected)
            .w_full()
            .px_2p5()
            .py_2()
            .gap_2p5()
            .items_center()
            .rounded(rems(0.7))
            .border_1()
            .border_color(border)
            .bg(bg)
            .cursor_pointer()
            .when(!active_cursor, |d| {
                d.hover(|s| s.bg(c.foreground.opacity(0.07)))
            })
            .child(
                div()
                    .w(rems(2.3))
                    .h(rems(3.15))
                    .flex_shrink_0()
                    .rounded(rems(0.38))
                    .overflow_hidden()
                    .bg(if active_cursor {
                        c.primary_foreground.opacity(0.14)
                    } else {
                        c.foreground.opacity(0.08)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_some(cover, |d, img| {
                        d.child(
                            img.size_full()
                                .rounded(rems(0.38))
                                .object_fit(ObjectFit::Cover),
                        )
                    })
                    .when(!has_cover, |d| {
                        d.child(Icon::new(IconName::Gamepad2).small().text_color(meta_fg))
                    }),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(title_fg)
                            .min_w_0()
                            .truncate()
                            .child(game.title.clone()),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .text_xs()
                            .text_color(meta_fg)
                            .when_some(StoreLogo::of_runner(game.runner()), |d, logo| {
                                d.child(logo.icon().xsmall().text_color(meta_fg))
                            })
                            .child(div().min_w_0().truncate().child(store_name(game.runner()))),
                    ),
            )
            .when(mod_count > 0, |d| {
                d.child(
                    h_flex()
                        .flex_shrink_0()
                        .px_1p5()
                        .py_0p5()
                        .gap_1()
                        .items_center()
                        .rounded(rems(0.45))
                        .bg(if active_cursor {
                            c.primary_foreground.opacity(0.18)
                        } else {
                            c.primary.opacity(0.20)
                        })
                        .text_xs()
                        .font_semibold()
                        .text_color(if active_cursor {
                            c.primary_foreground
                        } else {
                            c.foreground
                        })
                        .child(mod_count.to_string()),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                let changed = if let Some(ms) = &mut this.mod_store {
                    let prev = ms.game_ix;
                    ms.game_ix = vis_ix;
                    ms.focus = ModStoreFocus::Mods;
                    prev != vis_ix || ms._debounce_task.is_some()
                } else {
                    false
                };
                this.emit_cue(Cue::Confirm, cx);
                if changed {
                    this.reload_mod_store(cx);
                }
                this.focus.focus(window, cx);
                cx.notify();
            }))
            .into_any_element()
    }
}
