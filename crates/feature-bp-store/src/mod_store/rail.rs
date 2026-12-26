//! Left visual installed-games rail for Big Picture's Mod Hub.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems, uniform_list,
};
use irori_core::{GameInfo, Runner};
use irori_ui::components::{StoreLogo, art_img};
use irori_ui::i18n::t;

use super::{ModStoreFocus, ModStoreState};
use crate::BpStoreView;
use irori_ui::gamepad::GamepadInput;
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::glyphs::{active_kind, glyph};
use irori_ui_bigpicture::layout::Metrics;
use irori_ui_bigpicture::nav_sound::Cue;
use irori_ui_bigpicture::row_helpers::{
    bp_art_box, bp_empty_state, bp_h_box, bp_tag, bp_tint, bp_trunc,
};
use irori_ui_bigpicture::text::store_name;
use irori_ui_bigpicture::theme::CoverShape;

pub(super) fn store_meta_row(runner: Runner, fg: Hsla) -> Div {
    h_flex()
        .gap_1()
        .items_center()
        .text_xs()
        .text_color(fg)
        .when_some(StoreLogo::of_runner(&runner), |d, logo| {
            d.child(logo.icon().xsmall().text_color(fg))
        })
        .child(div().min_w_0().truncate().child(store_name(runner)))
}

struct RailRowMeta {
    vis_ix: usize,
    selected: bool,
    rail_focused: bool,
    mod_count: usize,
}

impl BpStoreView {
    pub(super) fn render_mod_games_rail(
        &self,
        ms: &ModStoreState,
        c: Colors,
        m: Metrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = active_kind(cx);
        let visible = ms.filtered_game_indices();
        let active_vis_ix = ms.game_ix.min(visible.len().saturating_sub(1));
        let rail_focused = ms.focus == ModStoreFocus::Games;
        let empty_query = ms.game_query.is_empty();

        let (chip_bg, chip_bd, chip_fg) = if empty_query {
            (
                bp_tint(c.foreground, c, 0.05, 0.04),
                c.foreground.opacity(0.09),
                c.muted_foreground,
            )
        } else {
            (
                c.primary.opacity(0.18),
                c.primary.opacity(0.6),
                c.foreground,
            )
        };
        let filter_chip = bp_h_box(0.6, chip_bg, chip_bd)
            .id("bp-mods-game-filter-btn")
            .role(Role::Button)
            .h(rems(2.2))
            .px_2p5()
            .gap_1p5()
            .cursor_pointer()
            .text_xs()
            .text_color(chip_fg)
            .when(rail_focused, |d| {
                d.child(glyph(GamepadInput::Search, kind, c, cx))
            })
            .child(Icon::new(IconName::Search).xsmall())
            .child(bp_trunc(
                if empty_query {
                    t("bigpicture.mods.filter_games")
                } else {
                    SharedString::from(format!("\"{}\"", ms.game_query))
                },
                chip_fg,
            ))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_mod_store_osk(true, cx);
                this.refocus(window, cx);
                cx.notify();
            }));

        let visible_len = visible.len();
        let scroll_body: AnyElement = if visible.is_empty() {
            bp_empty_state(
                IconName::Gamepad2,
                t(if ms.games.is_empty() {
                    "bigpicture.mods.no_games"
                } else {
                    "bigpicture.mods.no_matching_games"
                }),
                c,
            )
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
                            let game = ms.games.get(*visible_rc.get(vis_ix)?)?;
                            let meta = RailRowMeta {
                                vis_ix,
                                selected: vis_ix == active_vis_ix,
                                rail_focused,
                                mod_count: ms.mod_counts.get(&game.id()).copied().unwrap_or(0),
                            };
                            Some(
                                div()
                                    .w_full()
                                    .pb_1p5()
                                    .child(this.render_game_rail_row(game, meta, c, cx))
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
            .bg(bp_tint(c.foreground, c, 0.025, 0.02))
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
                    .child(bp_tag(
                        visible_len.to_string().into(),
                        c.foreground.opacity(0.08),
                        c.muted_foreground,
                    )),
            )
            .child(filter_chip)
            .child(scroll_body)
            .into_any_element()
    }

    fn render_game_rail_row(
        &self,
        game: &GameInfo,
        meta: RailRowMeta,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_cursor = meta.selected && meta.rail_focused;
        let cover = CoverShape::Portrait
            .art(game)
            .and_then(|url| art_img(url, 120, false, cx));

        let (bg, border, title_fg, meta_fg) = if active_cursor {
            (
                c.primary,
                c.primary,
                c.primary_foreground,
                c.primary_foreground.opacity(0.78),
            )
        } else if meta.selected {
            (
                bp_tint(c.primary, c, 0.18, 0.13),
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
        let (art_bg, tag_bg, tag_fg) = if active_cursor {
            (
                c.primary_foreground.opacity(0.14),
                c.primary_foreground.opacity(0.18),
                c.primary_foreground,
            )
        } else {
            (
                c.foreground.opacity(0.08),
                c.primary.opacity(0.20),
                c.foreground,
            )
        };

        let vis_ix = meta.vis_ix;
        bp_h_box(0.7, bg, border)
            .id(SharedString::from(format!(
                "bp-mod-game-{}",
                game.id().key()
            )))
            .role(Role::MenuItem)
            .aria_selected(meta.selected)
            .px_2p5()
            .py_2()
            .gap_2p5()
            .cursor_pointer()
            .when(!active_cursor, |d| {
                d.hover(|s| s.bg(c.foreground.opacity(0.07)))
            })
            .child(
                bp_art_box(cover, IconName::Gamepad2, meta_fg, art_bg, rems(0.38))
                    .w(rems(2.3))
                    .h(rems(3.15)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        bp_trunc(game.title.clone().into(), title_fg)
                            .text_sm()
                            .font_semibold(),
                    )
                    .child(store_meta_row(game.runner(), meta_fg)),
            )
            .when(meta.mod_count > 0, |d| {
                d.child(bp_tag(meta.mod_count.to_string().into(), tag_bg, tag_fg))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                let changed = this.mod_store.as_mut().is_some_and(|ms| {
                    let prev = ms.game_ix;
                    ms.game_ix = vis_ix;
                    ms.focus = ModStoreFocus::Mods;
                    prev != vis_ix || ms._debounce_task.is_some()
                });
                this.emit_cue(Cue::Confirm, cx);
                if changed {
                    this.reload_mod_store(cx);
                }
                this.refocus(window, cx);
                cx.notify();
            }))
            .into_any_element()
    }
}
