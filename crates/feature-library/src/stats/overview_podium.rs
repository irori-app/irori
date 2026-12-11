//! Bento Row 2 of Activity -> Overview: featured `#1` spotlight card, ranked
//! `#2..#6` cover shelf, and expandable `#7..#12` compact row.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Hsla, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window,
    div, linear_color_stop, linear_gradient, px, rems,
};
use irori_core::GameInfo;
use irori_services::LibrarySnapshot;
use irori_ui::components::{GameCover, SectionTitle, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible, panel};
use irori_ui::surface::{hairline, hairline_color, hover_wash, surface_inset};

use super::hero::chip;
use super::overview::{Overview, PeriodGame};
use super::overview_pulse::progress_bar;
use super::overview_view::{game_bar_color, series_colors};
use super::{StatsView, text};

const TOP_GAMES: usize = 12;
const TOP_COLLAPSED: usize = 6;

impl StatsView {
    /// Bento Row 2: `#1` spotlight + `#2..#6` ranked cover shelf + `#7..#12` expansion.
    pub(super) fn render_top_games(
        &self,
        o: &Overview,
        library: &LibrarySnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let top_games: Vec<(&PeriodGame, Arc<GameInfo>)> = o
            .games
            .iter()
            .filter_map(|g| Some((g, library.get(&g.id).cloned()?)))
            .take(TOP_GAMES)
            .collect();
        if top_games.is_empty() {
            return div().into_any_element();
        }
        let colors = series_colors(&o.chart, cx);
        let total_seconds = o.seconds.max(1);
        let new_count = o.new_games().count();
        let extra = top_games.len().saturating_sub(TOP_COLLAPSED);
        let expanded = self.overview_show_all_top;

        let (g0, info0) = &top_games[0];
        let c0 = game_bar_color(&o.chart, &colors, &g0.id, cx.theme().primary);
        let spotlight = self.render_spotlight_card(g0, info0, total_seconds, c0, window, cx);
        let shelf: Vec<AnyElement> = top_games
            .iter()
            .enumerate()
            .skip(1)
            .take(TOP_COLLAPSED - 1)
            .map(|(ix, (g, info))| {
                let c = game_bar_color(&o.chart, &colors, &g.id, cx.theme().chart_2);
                self.render_ranked_tile(ix + 1, g, info, total_seconds, c, cx)
            })
            .collect();
        let more_tiles: Vec<AnyElement> = if expanded && extra > 0 {
            top_games
                .iter()
                .enumerate()
                .skip(TOP_COLLAPSED)
                .map(|(ix, (g, info))| self.render_compact_rank_tile(ix + 1, g, info, cx))
                .collect()
        } else {
            Vec::new()
        };
        let (info_c, border_c) = (cx.theme().info, hairline_color(cx));
        let toggle = (extra > 0).then(|| {
            let (icon, label) = if expanded {
                (IconName::ChevronUp, t("library.stats.top.show_less"))
            } else {
                (
                    IconName::ChevronDown,
                    t_args(
                        "library.stats.top.show_more",
                        &[("count", &extra.to_string())],
                    ),
                )
            };
            Button::new("stats-top-toggle")
                .ghost()
                .small()
                .rounded_full()
                .border_1()
                .border_color(border_c)
                .icon(Icon::new(icon))
                .label(label)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.overview_show_all_top = !this.overview_show_all_top;
                    cx.notify();
                }))
        });

        panel(cx)
            .gap_4()
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(SectionTitle::new(t("library.stats.top.title")))
                            .when(new_count > 0, |row| {
                                row.child(chip(
                                    Some((IconName::Sparkles, info_c)),
                                    text::count(
                                        "library.stats.top.new_count_one",
                                        "library.stats.top.new_count_other",
                                        new_count as u64,
                                    ),
                                    info_c,
                                ))
                            }),
                    )
                    .children(toggle),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_stretch()
                    .gap_3()
                    .child(spotlight)
                    .when(!shelf.is_empty(), |row| {
                        row.child(
                            h_flex()
                                .flex_grow(3.)
                                .flex_basis(rems(32.))
                                .flex_wrap()
                                .items_stretch()
                                .gap_3()
                                .children(shelf),
                        )
                    }),
            )
            .when(!more_tiles.is_empty(), |col| {
                col.child(hairline(cx))
                    .child(h_flex().w_full().flex_wrap().gap_2p5().children(more_tiles))
            })
            .into_any_element()
    }

    fn render_spotlight_card(
        &self,
        g: &PeriodGame,
        info: &Arc<GameInfo>,
        total_seconds: u64,
        bar_color: Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let art_url = info.hero_art().or_else(|| info.cover_art());
        let ambient = art_url.and_then(|url| irori_ui::art::ambient(url, cx));
        let wash = if ambient.is_none() {
            art_url.and_then(|url| art_img(url, physical_width(rems(18.), window), false, cx))
        } else {
            None
        };
        let theme = cx.theme();
        let (muted, bg, accent, info_c, radius) = (
            theme.muted_foreground,
            theme.secondary,
            theme.warning,
            theme.info,
            theme.radius_lg,
        );
        let accent_fg = legible(accent, &[bg, theme.muted], TEXT_CONTRAST, cx);
        let mono = theme.mono_font_family.clone();
        let (border_c, hover, card_bg, pill_bg) = (
            hairline_color(cx),
            hover_wash(cx),
            theme
                .muted
                .opacity(if theme.mode.is_dark() { 0.45 } else { 0.6 }),
            theme.background.opacity(0.68),
        );
        let share = (g.seconds as f32 / total_seconds as f32).clamp(0., 1.);
        let share_pct = format!("{}%", (share * 100.).round() as u32);
        let detail = if g.sessions > 0 {
            format!(
                "{} · {}",
                text::duration(g.seconds),
                text::count(
                    "library.stats.sessions_one",
                    "library.stats.sessions_other",
                    g.sessions as u64
                )
            )
        } else {
            text::duration(g.seconds).to_string()
        };
        let scrim = linear_gradient(
            90.,
            linear_color_stop(bg.opacity(0.88), 0.),
            linear_color_stop(bg.opacity(0.68), 1.),
        );
        let id = g.id.clone();

        div()
            .id(ElementId::Name(format!("stats-top:{}", g.id.key()).into()))
            .keyboard_focusable(cx)
            .relative()
            .flex_grow(1.5)
            .flex_basis(rems(18.))
            .min_w(rems(16.))
            .rounded(radius)
            .overflow_hidden()
            .bg(card_bg)
            .border_1()
            .border_color(accent.opacity(0.32))
            .cursor_pointer()
            .hover(move |s| s.border_color(accent.opacity(0.55)).bg(hover))
            .on_click(
                cx.listener(move |this, _, window, cx| {
                    this.open_game_sheet(id.clone(), window, cx)
                }),
            )
            .when_some(ambient, |d, a| {
                d.child(
                    gpui_kit::img(a.backdrop)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .opacity(0.32),
                )
            })
            .when_some(wash, |d, img| {
                d.child(
                    img.absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .opacity(0.20),
                )
            })
            .child(div().absolute().inset_0().bg(scrim))
            .child(
                h_flex()
                    .relative()
                    .size_full()
                    .p_3p5()
                    .gap_3p5()
                    .items_center()
                    .child(GameCover::new(info.clone()).width(rems(5.5)).radius(px(6.)))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(chip(
                                        Some((IconName::Crown, accent_fg)),
                                        "#1".into(),
                                        accent_fg,
                                    ))
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(pill_bg)
                                            .border_1()
                                            .border_color(border_c)
                                            .font_family(mono.clone())
                                            .text_xs()
                                            .font_semibold()
                                            .child(share_pct),
                                    )
                                    .when(g.new, |r| {
                                        r.child(chip(None, t("library.stats.top.new"), info_c))
                                    }),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .font_bold()
                                    .line_clamp(2)
                                    .child(info.title.clone()),
                            )
                            .child(
                                div()
                                    .font_family(mono)
                                    .text_xs()
                                    .text_color(muted)
                                    .truncate()
                                    .child(detail),
                            )
                            .child(progress_bar(share, 5., bar_color, cx)),
                    ),
            )
            .into_any_element()
    }

    fn render_ranked_tile(
        &self,
        rank: usize,
        g: &PeriodGame,
        info: &Arc<GameInfo>,
        total_seconds: u64,
        bar_color: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (muted, info_c, badge_bg) = (
            theme.muted_foreground,
            theme.info,
            theme.background.opacity(0.80),
        );
        let (mono, hover, border_c) = (
            theme.mono_font_family.clone(),
            hover_wash(cx),
            hairline_color(cx),
        );
        let share = (g.seconds as f32 / total_seconds as f32).clamp(0., 1.);
        let share_pct = format!("{}%", (share * 100.).round() as u32);
        let id = g.id.clone();

        surface_inset(cx)
            .id(ElementId::Name(format!("stats-top:{}", g.id.key()).into()))
            .keyboard_focusable(cx)
            .flex()
            .flex_col()
            .flex_1()
            .min_w(rems(7.8))
            .p_2p5()
            .gap_2()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(
                cx.listener(move |this, _, window, cx| {
                    this.open_game_sheet(id.clone(), window, cx)
                }),
            )
            .child(
                div().relative().w_full().flex().justify_center().child(
                    div()
                        .relative()
                        .child(GameCover::new(info.clone()).width(rems(6.2)).radius(px(6.)))
                        .child(
                            div()
                                .absolute()
                                .top_1()
                                .left_1()
                                .px_1p5()
                                .py_0p5()
                                .rounded_full()
                                .bg(badge_bg)
                                .border_1()
                                .border_color(border_c)
                                .font_family(mono.clone())
                                .text_xs()
                                .font_bold()
                                .child(format!("#{rank}")),
                        )
                        .when(g.new, |d| {
                            d.child(div().absolute().top_1().right_1().child(chip(
                                None,
                                t("library.stats.top.new"),
                                info_c,
                            )))
                        }),
                ),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .truncate()
                            .child(info.title.clone()),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .font_family(mono)
                            .text_xs()
                            .text_color(muted)
                            .child(div().truncate().child(text::duration(g.seconds)))
                            .child(div().flex_shrink_0().child(share_pct)),
                    )
                    .child(progress_bar(share, 3., bar_color, cx)),
            )
            .into_any_element()
    }

    fn render_compact_rank_tile(
        &self,
        rank: usize,
        g: &PeriodGame,
        info: &Arc<GameInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (muted, mono, hover) = (
            theme.muted_foreground,
            theme.mono_font_family.clone(),
            hover_wash(cx),
        );
        let id = g.id.clone();
        surface_inset(cx)
            .id(ElementId::Name(format!("stats-top:{}", g.id.key()).into()))
            .keyboard_focusable(cx)
            .flex()
            .flex_row()
            .flex_1()
            .min_w(rems(12.5))
            .px_2p5()
            .py_2()
            .gap_2p5()
            .items_center()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(
                cx.listener(move |this, _, window, cx| {
                    this.open_game_sheet(id.clone(), window, cx)
                }),
            )
            .child(
                div()
                    .w(rems(1.6))
                    .flex_shrink_0()
                    .font_family(mono.clone())
                    .text_xs()
                    .font_bold()
                    .text_color(muted)
                    .child(format!("#{rank}")),
            )
            .child(GameCover::new(info.clone()).width(rems(1.9)).radius(px(4.)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .truncate()
                            .child(info.title.clone()),
                    )
                    .child(
                        div()
                            .font_family(mono)
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(text::duration(g.seconds)),
                    ),
            )
            .into_any_element()
    }
}
