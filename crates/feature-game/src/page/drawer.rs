//! The page as a summary in the library grid's drawer: the hero art with the
//! title or logo, the primary action, the game's tools and rating, three
//! tiles (played, last played, sessions), a few screenshots and the overview,
//! then the way to the full page. Every piece is the page's own, so the
//! drawer and the page never disagree.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement, Role,
    SharedString, StatefulInteractiveElement as _, Styled, StyledImage as _, Window, div,
    linear_color_stop, linear_gradient, rems,
};
use irori_core::GameInfo;
use irori_core::util::unix_now;
use irori_ui::components::{ArtImage, GameCover, StoreLogo, art_image, art_loading, art_missing};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::{Route, models, navigate};

use super::GamePage;
use super::focus_body::header_pill;
use super::kpi::{hltb_kpi_body, hltb_status_text};
use crate::i18n::playtime_label;
use crate::load::{Load, format_day};
use crate::state::{PrimaryAction, completion_percent};

/// Screenshots the drawer shows, two to a row; the last counts the rest.
const SHOTS: usize = 4;
/// Pixel width screenshots are decoded at in the drawer.
const SHOT_WIDTH: u32 = 480;
/// Pixel width the hero art is decoded at: drawers stay narrow.
const HERO_WIDTH: u32 = 720;
/// Width of the overlapping vertical cover in the drawer header, in rem.
const DRAWER_COVER_REM: f32 = 4.5;

impl GamePage {
    /// The whole drawer, scrolling as one column.
    pub(super) fn render_drawer(
        &mut self,
        game: &Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let action = self.primary_action(cx).unwrap_or(PrimaryAction::Install);
        let hero = self.render_drawer_hero(game, cx);
        let primary = self.render_primary(action, game, true, cx);
        let status = self.render_status_line(game, cx);
        let tools = self.render_tools(game, cx);
        let tiles = self.render_drawer_tiles(cx);
        let rating = self.render_drawer_rating(cx);
        let achievements = self.render_drawer_achievements(cx);
        let hltb = self.render_drawer_hltb(cx);
        let left_off = self.render_left_off(game, cx);
        let shots = self.render_drawer_shots(cx);
        let overview = self.render_drawer_overview(game);
        let viewer = self.render_viewer(window, cx);
        div()
            .size_full()
            .relative()
            .child(
                v_flex()
                    .id("game-drawer-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(hero)
                    .child(
                        v_flex()
                            .w_full()
                            .px_4()
                            .pt_3()
                            .pb_6()
                            .gap_3p5()
                            .when(action != PrimaryAction::ReadOnly, |col| col.child(primary))
                            .children(status)
                            .child(tools)
                            .child(tiles)
                            .child(rating)
                            .children(achievements)
                            .children(hltb)
                            .child(left_off)
                            .children(shots)
                            .children(overview)
                            .child(
                                h_flex()
                                    .pt_1()
                                    .w_full()
                                    .child(super::hero::open_page_button(&self.id).w_full()),
                            ),
                    ),
            )
            .vertical_scrollbar(&self.scroll)
            .children(viewer)
            .into_any_element()
    }

    /// The hero art across the drawer fading seamlessly into the background,
    /// with the store pill on top and the overlapping vertical cover beside
    /// the title and metadata line at the foot.
    fn render_drawer_hero(&self, game: &Arc<GameInfo>, cx: &mut Context<Self>) -> AnyElement {
        let image = match game.hero_art() {
            Some(url) => art_image(url, HERO_WIDTH, false, cx),
            None => ArtImage::Missing,
        };
        let store = game
            .system
            .as_deref()
            .and_then(irori_engines::systems::get)
            .map_or(game.runner().store_name(), |s| s.name.as_str());
        let theme = cx.theme();
        let bg = theme.background;
        let is_dark = theme.mode.is_dark();
        let hairline = irori_ui::surface::hairline_color(cx);
        let mark = StoreLogo::of_runner(game.runner()).map(|logo| logo.icon().xsmall());
        let store_pill = h_flex()
            .items_center()
            .gap_1p5()
            .px_2p5()
            .py_0p5()
            .rounded_full()
            .bg(self.ink.panel)
            .border_1()
            .border_color(hairline)
            .text_xs()
            .font_bold()
            .text_color(self.ink.text)
            .children(mark)
            .child(SharedString::from(store.to_uppercase()));
        let cover_edge = if is_dark {
            gpui_kit::white().opacity(0.18)
        } else {
            gpui_kit::black().opacity(0.1)
        };
        let cover = div()
            .w(rems(DRAWER_COVER_REM))
            .flex_shrink_0()
            .rounded(theme.radius_lg)
            .overflow_hidden()
            .shadow_lg()
            .border_1()
            .border_color(cover_edge)
            .child(GameCover::new(game.clone()).width(rems(DRAWER_COVER_REM)));
        let meta = self.render_meta_line(game, cx);
        let identity = h_flex().w_full().items_end().gap_3().child(cover).child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .pb_0p5()
                .child(
                    div()
                        .text_lg()
                        .font_extrabold()
                        .text_color(self.ink.text)
                        .line_clamp(2)
                        .child(game.title.clone()),
                )
                .children(meta.map(|m| {
                    div()
                        .text_xs()
                        .text_color(self.ink.muted)
                        .line_clamp(1)
                        .child(m)
                })),
        );
        div()
            .relative()
            .w_full()
            .flex_shrink_0()
            .min_h(rems(11.5))
            .overflow_hidden()
            .bg(theme.muted)
            .child(match image {
                ArtImage::Ready(img) => img
                    .image_cache(&self.image_cache)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                ArtImage::Loading => div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .child(art_loading())
                    .into_any_element(),
                ArtImage::Missing => div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .child(art_missing(cx))
                    .into_any_element(),
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(bg.opacity(0.16), 0.),
                        linear_color_stop(bg, 1.),
                    )),
            )
            .child(
                v_flex()
                    .relative()
                    .w_full()
                    .px_4()
                    .pt_3()
                    .pb_2()
                    .gap_6()
                    .child(h_flex().w_full().items_center().child(store_pill))
                    .child(identity),
            )
            .into_any_element()
    }

    /// Inline rating row styled as a hairline rounded capsule container.
    fn render_drawer_rating(&self, cx: &mut Context<Self>) -> AnyElement {
        let hairline = irori_ui::surface::hairline_color(cx);
        let (_, stars) = self.rating_stars("game-rating", &[self.ink.panel], cx);
        h_flex()
            .w_full()
            .px_3()
            .py_2()
            .gap_2()
            .items_center()
            .justify_between()
            .rounded(cx.theme().radius_lg)
            .bg(self.ink.panel)
            .border_1()
            .border_color(hairline)
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(self.ink.panel_muted)
                    .child(t("game.rating.label")),
            )
            .child(stars)
            .into_any_element()
    }

    /// Conditional compact Achievements card for the Grid Drawer: hidden when
    /// the game has no achievements; clicking opens the full Game Page.
    fn render_drawer_achievements(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let items = self.achievements.ready().filter(|a| !a.is_empty())?;
        let done = items.iter().filter(|a| a.is_unlocked()).count();
        let pct = completion_percent(done, items.len());
        let complete = pct >= 100;
        let (radius_lg, success, primary, warning, sec_bg, mono) = {
            let theme = cx.theme();
            (
                theme.radius_lg,
                theme.success,
                theme.primary,
                theme.warning,
                theme.secondary,
                theme.mono_font_family.clone(),
            )
        };
        let hairline = irori_ui::surface::hairline_color(cx);
        let hbg = irori_ui::surface::hover_wash(cx);
        let (pm, tx) = (self.ink.panel_muted, self.ink.text);

        let pct_pill = header_pill(
            if complete {
                format!("{pct}% ✓").into()
            } else {
                format!("{pct}%").into()
            },
            Some(if complete {
                success.opacity(0.55)
            } else {
                primary.opacity(0.45)
            }),
            if complete { success } else { tx },
            cx,
        );
        let icons: Vec<AnyElement> = items
            .iter()
            .filter(|a| a.is_unlocked())
            .take(4)
            .enumerate()
            .map(|(i, ach)| {
                let icon_el: AnyElement = (!ach.image_unlocked.is_empty())
                    .then(|| match art_image(&ach.image_unlocked, 64, true, cx) {
                        ArtImage::Ready(img) => Some(
                            img.image_cache(&self.image_cache)
                                .size_full()
                                .object_fit(ObjectFit::Cover)
                                .into_any_element(),
                        ),
                        _ => None,
                    })
                    .flatten()
                    .unwrap_or_else(|| {
                        Icon::new(IconName::Trophy)
                            .xsmall()
                            .text_color(primary)
                            .into_any_element()
                    });
                div()
                    .id(("drawer-ach-icon", i))
                    .size(rems(1.4))
                    .rounded(rems(0.38))
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(sec_bg)
                    .border_1()
                    .border_color(hairline)
                    .child(icon_el)
                    .into_any_element()
            })
            .collect();
        let extra = done.saturating_sub(icons.len());
        let id = self.id.clone();

        Some(
            v_flex()
                .id("drawer-achievements-card")
                .debug_selector(|| "drawer-achievements-card".into())
                .role(Role::Button)
                .aria_label(t("game.header.achievements"))
                .keyboard_focusable(cx)
                .cursor_pointer()
                .w_full()
                .p_3()
                .gap_2()
                .rounded(radius_lg)
                .bg(self.ink.panel)
                .border_1()
                .border_color(hairline)
                .hover(move |s| s.bg(hbg))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .size(rems(1.3))
                                        .rounded_full()
                                        .bg(warning.opacity(0.15))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            Icon::new(IconName::Trophy)
                                                .xsmall()
                                                .text_color(warning),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(pm)
                                        .child(t("game.header.achievements")),
                                ),
                        )
                        .child(pct_pill),
                )
                .child(
                    h_flex()
                        .w_full()
                        .items_baseline()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_extrabold()
                                .font_family(mono)
                                .text_color(tx)
                                .child(format!("{done} / {}", items.len())),
                        )
                        .child(Icon::new(IconName::ChevronRight).xsmall().text_color(pm)),
                )
                .child(Progress::new("drawer-ach-bar").value(pct as f32))
                .when(!icons.is_empty(), |col| {
                    col.child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_1p5()
                            .children(icons)
                            .when(extra > 0, |r| {
                                r.child(header_pill(format!("+{extra}").into(), None, pm, cx))
                            }),
                    )
                })
                .on_click(move |_, _, cx| navigate(Route::Game(id.clone()), cx))
                .into_any_element(),
        )
    }

    /// Compact HowLongToBeat progress card for the Grid Drawer.
    fn render_drawer_hltb(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let h = self.compat.ready()?.how_long_to_beat.as_ref()?;
        let mins = models(cx).library.read(cx).playtime_minutes(&self.id);
        let played_h = mins as f32 / 60.;
        let (pm, tx) = (self.ink.panel_muted, self.ink.text);
        let body = hltb_kpi_body(h, played_h, false, self.ink.panel, pm, tx, cx)?;
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);
        let info = theme.info;
        let head_val = hltb_status_text(h, played_h).or_else(|| {
            h.main
                .filter(|&v| v > 0.)
                .map(|v| SharedString::from(super::compat::hours(Some(v))))
        });
        Some(
            v_flex()
                .id("drawer-hltb-card")
                .w_full()
                .p_3()
                .gap_2()
                .rounded(theme.radius_lg)
                .bg(self.ink.panel)
                .border_1()
                .border_color(hairline)
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .size(rems(1.3))
                                        .rounded_full()
                                        .bg(info.opacity(0.15))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            Icon::new(IconName::Hourglass)
                                                .xsmall()
                                                .text_color(info),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(pm)
                                        .child("HowLongToBeat"),
                                ),
                        )
                        .when_some(head_val, |r, val| {
                            r.child(
                                div()
                                    .text_xs()
                                    .font_bold()
                                    .font_family(theme.mono_font_family.clone())
                                    .text_color(tx)
                                    .child(val),
                            )
                        }),
                )
                .child(body)
                .into_any_element(),
        )
    }

    /// Played, last played and sessions, as three tiles.
    fn render_drawer_tiles(&self, cx: &Context<Self>) -> AnyElement {
        let record = models(cx)
            .library
            .read(cx)
            .user
            .playtime
            .get(&self.id.key())
            .cloned();
        let dash = || SharedString::from("—");
        let minutes = record.as_ref().map_or(0, |r| r.total_minutes);
        let last = record.as_ref().and_then(|r| r.last_played.clone());
        let played = match (minutes, &last) {
            (0, None) => dash(),
            _ => playtime_label(minutes, last.is_some()),
        };
        let last = last.map_or_else(dash, |l| format_day(&l, unix_now() as i64).into());
        let sessions = match &self.timeline.data {
            Load::Ready(timeline) if timeline.played > 0 => {
                SharedString::from(timeline.played.to_string())
            }
            _ => record
                .as_ref()
                .and_then(|r| r.play_count)
                .filter(|&c| c > 0)
                .map_or_else(dash, |c| SharedString::from(c.to_string())),
        };
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);
        let (panel_bg, panel_muted, text_fg) =
            (self.ink.panel, self.ink.panel_muted, self.ink.text);
        let tile = |label: SharedString, value: SharedString| {
            v_flex()
                .flex_1()
                .min_w_0()
                .px_3()
                .py_2()
                .gap_0p5()
                .rounded(theme.radius_lg)
                .bg(panel_bg)
                .border_1()
                .border_color(hairline)
                .child(
                    div()
                        .text_xs()
                        .text_color(panel_muted)
                        .truncate()
                        .child(label),
                )
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(text_fg)
                        .truncate()
                        .child(value),
                )
        };
        h_flex()
            .w_full()
            .gap_2()
            .child(tile(t("game.info.playtime"), played))
            .child(tile(t("game.info.last_played"), last))
            .child(tile(t("game.panel.sessions"), sessions))
            .into_any_element()
    }

    /// Up to four screenshots, two to a row; the last says how many more
    /// there are. Each opens the viewer.
    fn render_drawer_shots(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shots = self.screenshots();
        if shots.is_empty() {
            return None;
        }
        let shown = shots.len().min(SHOTS);
        let more = (shots.len() > SHOTS).then(|| shots.len() - SHOTS + 1);
        let theme = cx.theme();
        let (scrim, on_scrim, muted_bg) = (
            theme.background.opacity(0.72),
            theme.foreground,
            theme.muted,
        );
        let mut tiles: Vec<AnyElement> = shots
            .iter()
            .take(shown)
            .enumerate()
            .map(|(index, url)| {
                let content = match art_image(url, SHOT_WIDTH, false, cx) {
                    ArtImage::Ready(img) => img
                        .image_cache(&self.image_cache)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    ArtImage::Loading => art_loading(),
                    ArtImage::Missing => art_missing(cx),
                };
                let extra = more.filter(|_| index + 1 == shown);
                div()
                    .id(("drawer-screenshot", index))
                    .keyboard_focusable(cx)
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .aspect_ratio(16. / 9.)
                    .rounded_md()
                    .overflow_hidden()
                    .bg(muted_bg)
                    .cursor_pointer()
                    .child(content)
                    .when_some(extra, |d, n| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(scrim)
                                .text_color(on_scrim)
                                .text_xl()
                                .font_bold()
                                .child(t_args(
                                    "game.screenshots.more",
                                    &[("count", &n.to_string())],
                                )),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_screenshot(index, window, cx)
                    }))
                    .into_any_element()
            })
            .collect();
        // A lone last screenshot keeps half the row.
        if tiles.len() % 2 == 1 && tiles.len() > 1 {
            tiles.push(div().flex_1().into_any_element());
        }
        let mut rows = Vec::new();
        let mut tiles = tiles.into_iter();
        while let Some(first) = tiles.next() {
            rows.push(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(first)
                    .children(tiles.next()),
            );
        }
        Some(
            v_flex()
                .w_full()
                .gap_2()
                .child(super::section_title(
                    t("game.info.tab_screenshots"),
                    cx.theme().foreground,
                ))
                .children(rows)
                .into_any_element(),
        )
    }

    /// The store's description, cut to a few paragraphs; the full page has
    /// the rest.
    fn render_drawer_overview(&self, game: &GameInfo) -> Option<AnyElement> {
        let text = match &self.extra {
            Load::Ready(e) => e
                .short_description
                .clone()
                .or_else(|| e.description.clone())
                .or_else(|| game.description.clone()),
            _ => game.description.clone(),
        }
        .filter(|d| !d.trim().is_empty())?;
        Some(
            v_flex()
                .w_full()
                .gap_2()
                .child(super::section_title(
                    t("game.panel.overview"),
                    self.ink.text,
                ))
                .child(
                    div()
                        .w_full()
                        .max_h(rems(16.))
                        .overflow_hidden()
                        .text_sm()
                        .child(irori_ui::rich_text::rich_text(
                            "drawer-description",
                            &self.id,
                            &text,
                        )),
                )
                .into_any_element(),
        )
    }
}
