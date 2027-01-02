//! The page as a summary in the library grid's drawer: a single clean scroll
//! stream with the hero art, primary action, tools, three tiles, compact
//! achievements and HowLongToBeat cards, where-I-left-off note, screenshots,
//! about, latest news, related games, centered circular SVG links, and a
//! sticky bottom footer with install size and the full-page link.

mod chrome;

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement as _, Styled, Window, div, rems,
};
use irori_core::{GameInfo, util::unix_now};
use irori_ui::components::hero_seam_fade;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;
use irori_ui::{Route, models, navigate};

use super::focus_body::ach_pct_pill;
use super::kpi::{hltb_kpi_body, hltb_status_text};
use super::ui::{art_cover_tile, between_row, fill_layer, trunc_sm, trunc_xs, xs};
use super::{GamePage, InfoTab};
use crate::detail_rows::DrawerSection;
use crate::i18n::playtime_label;
use crate::load::{Load, format_day};
use crate::state::{PrimaryAction, completion_percent};

pub(super) const HERO_WIDTH: u32 = chrome::HERO_WIDTH;
const SHOTS: usize = 4;
const SHOT_WIDTH: u32 = 480;

impl GamePage {
    /// The whole drawer: a single vertical scroll stream above a sticky footer
    /// showing install size and the Open game page button.
    pub(super) fn render_drawer(
        &mut self,
        game: &Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = models(cx).settings.read(cx).app.ui.clone();
        let hidden = self.install_display.hidden_detail_rows.clone();
        let shows = |section: DrawerSection| ui.drawer_section_shown(section, &hidden);
        let action = self.primary_action(cx).unwrap_or(PrimaryAction::Install);
        let hero = self.render_drawer_hero(game, &ui, &hidden, cx);
        let primary = self.render_primary(action, game, true, cx);
        let status = self.render_status_line(game, cx);
        let tools = self.render_tools(game, cx);
        let tiles = shows(DrawerSection::Stats).then(|| self.render_drawer_tiles(cx));
        let achievements = shows(DrawerSection::Achievements)
            .then(|| self.render_drawer_achievements(cx))
            .flatten();
        let hltb = shows(DrawerSection::HowLongToBeat)
            .then(|| self.render_drawer_hltb(cx))
            .flatten();
        let left_off = shows(DrawerSection::Notes).then(|| {
            div()
                .debug_selector(|| "drawer-left-off".into())
                .w_full()
                .child(self.render_left_off(game, cx))
        });
        let shots = shows(DrawerSection::Screenshots)
            .then(|| self.render_drawer_shots(cx))
            .flatten();
        let overview = shows(DrawerSection::Overview)
            .then(|| self.render_drawer_overview(game, ui.about_section_size.clamp_rem()))
            .flatten();
        let news = shows(DrawerSection::News)
            .then(|| self.render_focus_news_card(window, cx))
            .flatten();
        let related = shows(DrawerSection::Related)
            .then(|| self.render_drawer_related(game, cx))
            .flatten();
        let links = shows(DrawerSection::Links)
            .then(|| self.render_drawer_links(game, cx))
            .flatten();
        let footer = self.render_drawer_footer(game, cx);
        let viewer = self.render_viewer(window, cx);

        let has_seam = game.hero_art().is_some()
            && ui.hero_banner_strength > 0
            && !irori_ui::theme::reduce_transparency(cx)
            && !ui.library_info_panel_solid;
        let seam_fade = has_seam.then(|| hero_seam_fade(3.5, cx.theme().background));

        v_flex()
            .size_full()
            .relative()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .relative()
                    .child(
                        v_flex()
                            .id("game-drawer-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(hero)
                            .child(
                                div().relative().w_full().children(seam_fade).child(
                                    v_flex()
                                        .relative()
                                        .w_full()
                                        .px_4()
                                        .pt_3()
                                        .pb_5()
                                        .gap_3p5()
                                        .when(action != PrimaryAction::ReadOnly, |col| {
                                            col.child(primary)
                                        })
                                        .children(status)
                                        .child(h_flex().w_full().justify_center().child(tools))
                                        .children(tiles)
                                        .children(achievements)
                                        .children(hltb)
                                        .children(left_off)
                                        .children(shots)
                                        .children(overview)
                                        .children(news)
                                        .children(related)
                                        .children(links),
                                ),
                            ),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
            .child(footer)
            .children(viewer)
            .into_any_element()
    }

    /// Conditional compact Achievements card for the Grid Drawer.
    fn render_drawer_achievements(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let items = self.achievements.ready().filter(|a| !a.is_empty())?;
        let done = items.iter().filter(|a| a.is_unlocked()).count();
        let partial = irori_core::Achievement::partial_list(items);
        let pct = completion_percent(done, items.len());
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let hbg = irori_ui::surface::hover_wash(cx);
        let (pm, tx) = (self.ink.panel_muted, self.ink.text);
        let highlight = self.render_achievement_highlight_row(items, done, "drawer-ach", cx);
        let id = self.id.clone();

        Some(
            super::panel(self.ink.panel, cx)
                .id("drawer-achievements-card")
                .debug_selector(|| "drawer-achievements-card".into())
                .role(Role::Button)
                .aria_label(t("game.header.achievements"))
                .keyboard_focusable(cx)
                .cursor_pointer()
                .p_3()
                .gap_2()
                .hover(move |s| s.bg(hbg))
                .child(
                    between_row()
                        .child(
                            h_flex()
                                .min_w_0()
                                .items_center()
                                .gap_1p5()
                                .child(icon_halo(IconName::Trophy, c.warning, rems(1.3), cx))
                                .child(trunc_xs(t("game.header.achievements"), pm).font_semibold())
                                .child(xs("·", pm))
                                .child(
                                    xs(
                                        if partial {
                                            done.to_string()
                                        } else {
                                            format!("{done} / {}", items.len())
                                        },
                                        tx,
                                    )
                                    .flex_shrink_0()
                                    .font_bold()
                                    .font_family(mono),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1()
                                .when(!partial, |d| d.child(ach_pct_pill(pct, tx, cx)))
                                .child(Icon::new(IconName::ChevronRight).xsmall().text_color(pm)),
                        ),
                )
                .when(!partial, |d| {
                    d.child(Progress::new("drawer-ach-bar").value(pct as f32))
                })
                .children(highlight)
                .on_click(move |_, _, cx| {
                    super::info::set_pending_tab(id.clone(), InfoTab::Achievements, cx);
                    navigate(Route::Game(id.clone()), cx);
                })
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
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let head_val = hltb_status_text(h, played_h).or_else(|| {
            h.main
                .filter(|&v| v > 0.)
                .map(|v| SharedString::from(super::compat::hours(Some(v))))
        });
        Some(
            super::panel(self.ink.panel, cx)
                .id("drawer-hltb-card")
                .debug_selector(|| "drawer-hltb-card".into())
                .p_3()
                .gap_2()
                .child(
                    between_row()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(icon_halo(IconName::Hourglass, c.info, rems(1.3), cx))
                                .child(xs("HowLongToBeat", pm).font_semibold()),
                        )
                        .when_some(head_val, |r, val| {
                            r.child(xs(val, tx).font_bold().font_family(mono))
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
        let radius = cx.theme().radius_lg;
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
                .rounded(radius)
                .bg(panel_bg)
                .border_1()
                .border_color(hairline)
                .child(trunc_xs(label, panel_muted))
                .child(trunc_sm(value, text_fg).font_semibold())
        };
        h_flex()
            .id("drawer-tiles-row")
            .debug_selector(|| "drawer-tiles-row".into())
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
        let c = UiColors::of(cx);
        let scrim = c.bg.opacity(0.72);
        let mut tiles: Vec<AnyElement> = shots
            .iter()
            .take(shown)
            .enumerate()
            .map(|(index, url)| {
                let content = art_cover_tile(url, SHOT_WIDTH, &self.image_cache, cx);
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
                    .bg(c.muted_bg)
                    .cursor_pointer()
                    .child(content)
                    .when_some(extra, |d, n| {
                        d.child(
                            fill_layer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(scrim)
                                .text_color(c.fg)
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
                .id("drawer-shots-section")
                .debug_selector(|| "drawer-shots-section".into())
                .w_full()
                .gap_2()
                .child(super::section_title(t("game.info.tab_screenshots"), c.fg))
                .children(rows)
                .into_any_element(),
        )
    }

    /// The store's description, clamped according to `aboutSectionSize`.
    fn render_drawer_overview(
        &self,
        game: &GameInfo,
        clamp_rem: Option<f32>,
    ) -> Option<AnyElement> {
        let text = self.description_text(game, true)?;
        Some(
            v_flex()
                .id("drawer-overview-section")
                .debug_selector(|| "drawer-overview-section".into())
                .w_full()
                .gap_2()
                .child(super::section_title(
                    t("game.panel.overview"),
                    self.ink.text,
                ))
                .child(
                    div()
                        .id("drawer-overview-body")
                        .debug_selector(|| "drawer-overview-body".into())
                        .w_full()
                        .when_some(clamp_rem, |d, max_h| d.max_h(rems(max_h)).overflow_hidden())
                        .text_sm()
                        .child(irori_ui_dialogs::rich_text::rich_text(
                            "drawer-description",
                            &self.id,
                            text,
                        )),
                )
                .into_any_element(),
        )
    }
}
