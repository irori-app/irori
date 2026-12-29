//! A game's 10-foot experience: full-bleed Hero Game Page (`header` +
//! horizontal `tabs` rendering `overview`, `achievements`, `news`, and
//! `details` inline), left-rail `options` sub-view, and full-height borderless
//! screenshot lightbox.

pub(crate) mod achievements;
pub(crate) mod cheats;
pub(crate) mod header;
pub(crate) mod news;
pub(crate) mod options;
pub(crate) mod overview;
pub(crate) mod preview;
pub(crate) mod tabs;
pub(crate) mod textures;

pub(crate) use achievements::{AchCache, RarityTier};
pub(crate) use overview::{hero_description, hero_tags, overview_screenshots};

use std::sync::Arc;

use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};
use irori_core::{ExtraInfo, settings::WineInstallation};
use irori_services::GameAchievements;
use irori_services_backups::GameBackups;
use irori_services_discover::GameNewsResult;
use irori_services_mods::GameModsSummary;
use irori_ui::motion::rise_in;

use super::{BigPictureView, Colors, PageView};
use crate::layout::Metrics;
use crate::model::{GameAction, GameState, main_action};

/// Breakpoint below which the Hero lower columns and left-rail sub-views stack
/// into a single column (e.g. Steam Deck at 150%+ manual zoom).
pub(crate) const NARROW_BELOW: f32 = 64.0;
/// Maximum content width of the Hero page so ultrawide monitors keep readable
/// proportions while the full-bleed hero artwork frames the screen.
pub(crate) const HERO_MAX_W: f32 = 124.0;
/// Maximum content width of the Options split view (`19.5` rail + `<= 72` pane).
pub(crate) const OPTIONS_MAX_W: f32 = 96.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageLayout {
    Narrow,
    Wide,
}

impl PageLayout {
    pub(crate) fn of(width_rem: f32) -> Self {
        if width_rem < NARROW_BELOW {
            Self::Narrow
        } else {
            Self::Wide
        }
    }
}

/// Buttons on the Hero page's horizontal action bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeroBarButton {
    Primary(GameAction),
    Stop,
    Status,
    Options,
    Favourite,
}

pub(crate) fn hero_bar_buttons(state: GameState) -> Vec<HeroBarButton> {
    if state.read_only {
        return vec![HeroBarButton::Status, HeroBarButton::Favourite];
    }
    if state.playing {
        return vec![
            HeroBarButton::Primary(GameAction::BackToGame),
            HeroBarButton::Stop,
            HeroBarButton::Status,
            HeroBarButton::Options,
            HeroBarButton::Favourite,
        ];
    }
    vec![
        HeroBarButton::Primary(main_action(state)),
        HeroBarButton::Status,
        HeroBarButton::Options,
        HeroBarButton::Favourite,
    ]
}

/// Cached ProtonDB and Steam Deck ratings read off disk / wiki off the UI thread.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CachedCompat {
    pub(crate) protondb: Option<&'static str>,
    pub(crate) steam_deck: Option<&'static str>,
}

/// Cached HowLongToBeat milestones in hours (Main, Main + Extras, Completionist).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct HltbSummary {
    pub(crate) main: Option<f32>,
    pub(crate) main_extra: Option<f32>,
    pub(crate) completionist: Option<f32>,
}

impl HltbSummary {
    pub(crate) fn from_hours(main: u32, main_extra: u32, completionist: u32) -> Option<Self> {
        Self::from_durations([main, main_extra, completionist].map(|v| v as f32))
    }
    pub(crate) fn from_durations([main, main_extra, completionist]: [f32; 3]) -> Option<Self> {
        let to_opt = |h: f32| (h > 0.).then_some(h);
        let out = Self {
            main: to_opt(main),
            main_extra: to_opt(main_extra),
            completionist: to_opt(completionist),
        };
        (out.main.is_some() || out.main_extra.is_some() || out.completionist.is_some())
            .then_some(out)
    }
}

/// Game page extras loaded asynchronously off the UI thread.
#[derive(Debug, Clone, Default)]
pub(crate) struct PageExtras {
    pub(crate) compat: Option<CachedCompat>,
    pub(crate) extra: Option<ExtraInfo>,
    pub(crate) achievements: Option<GameAchievements>,
    pub(crate) achievement_list: Option<Arc<Vec<irori_core::Achievement>>>,
    pub(crate) hltb: Option<HltbSummary>,
    pub(crate) news: Option<GameNewsResult>,
    pub(crate) related: Vec<irori_services::related::Related>,
    pub(crate) mods: GameModsSummary,
    pub(crate) needs_prepare: bool,
    pub(crate) matched_bundled: Vec<std::path::PathBuf>,
    pub(crate) wine_builds: Vec<WineInstallation>,
    pub(crate) ludusavi_installed: Option<bool>,
    pub(crate) ludusavi_backups: Option<GameBackups>,
    pub(crate) sc_controller: irori_services::sc_controller::ScControllerStatus,
    pub(crate) theme_tracks_path: Option<String>,
    pub(crate) theme_tracks: Vec<String>,
}

#[cfg(test)]
#[test]
fn hltb_partial_preserves_categories_and_minutes() {
    let h = HltbSummary::from_durations([20. / 60., 0., 3.]).unwrap();
    assert_eq!(h.main, Some(20. / 60.));
    assert_eq!(h.main_extra, None);
    assert_eq!(h.completionist, Some(3.));
    assert!(HltbSummary::from_durations([0.; 3]).is_none());
}

impl BigPictureView {
    /// True 100% fullscreen screenshot lightbox rendered at the Big Picture
    /// root layer above the top bar and bottom hints bar.
    pub(super) fn render_page_lightbox(
        &self,
        c: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ix = self.page.as_ref()?.screenshot_lightbox?;
        let game = self.page_game(cx)?;
        self.render_screenshot_lightbox(&game, ix, c, window, cx)
    }

    pub(super) fn render_page(
        &mut self,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(game) = self.page_game(cx) else {
            return div().into_any_element();
        };
        let state = self.page_state(&game, cx);
        let view = self.page.as_ref().map_or(PageView::Hero, |p| p.view);
        let show_log = self.show_log && (state.installed || state.playing);
        self.sync_log(show_log.then(|| game.id()).as_ref(), cx);

        let key = game.id().key();

        let content: AnyElement = match view {
            PageView::Options => self.render_options_view(&game, state, c, m, window, cx),
            PageView::Hero => {
                use gpui_kit::prelude::FluentBuilder as _;
                let hero_scroll = self
                    .page
                    .as_ref()
                    .map(|p| p.hero_scroll.clone())
                    .unwrap_or_default();
                let news_enabled = irori_ui::models(cx).settings.read(cx).app.news;
                let active_tab = self.page.as_ref().map_or(tabs::HeroTab::Overview, |p| {
                    p.active_hero_tab(news_enabled, cx)
                });
                let narrow_tabs = (!show_log && m.width < NARROW_BELOW)
                    .then(|| self.render_hero_tab_bar(false, c, cx))
                    .flatten();

                let body: AnyElement = if show_log || active_tab == tabs::HeroTab::Overview {
                    let header = self.render_page_header(&game, state, c, m, window, cx);
                    let lower = if show_log {
                        div()
                            .w_full()
                            .h(rems(28.0))
                            .child(self.render_log(c, window, cx))
                            .into_any_element()
                    } else {
                        self.render_hero_tab_body(&game, state, c, m, window, cx)
                    };
                    v_flex()
                        .id("bp-hero-scroll")
                        .flex_1()
                        .min_h_0()
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&hero_scroll)
                        .on_scroll_wheel(cx.listener(|this, _, _, cx| {
                            if let Some(p) = &mut this.page
                                && !p.loads.expanded
                            {
                                p.loads.expanded = true;
                                this.sync_page_sections(cx);
                            }
                        }))
                        .px(rems(m.gutter))
                        .pt_2()
                        .child(
                            v_flex()
                                .w_full()
                                .flex_shrink_0()
                                .max_w(rems(HERO_MAX_W))
                                .mx_auto()
                                .gap_6()
                                .pb_10()
                                .child(header)
                                .child(lower),
                        )
                        .into_any_element()
                } else if active_tab == tabs::HeroTab::Details {
                    let details = self.render_hero_tab_body(&game, state, c, m, window, cx);
                    v_flex()
                        .id("bp-hero-scroll")
                        .flex_1()
                        .min_h_0()
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&hero_scroll)
                        .px(rems(m.gutter))
                        .pt_3()
                        .child(
                            v_flex()
                                .w_full()
                                .flex_shrink_0()
                                .max_w(rems(HERO_MAX_W))
                                .mx_auto()
                                .pb_10()
                                .child(details),
                        )
                        .into_any_element()
                } else {
                    let full_body = self.render_hero_tab_body(&game, state, c, m, window, cx);
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .size_full()
                        .px(rems(m.gutter))
                        .py_3()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .max_w(rems(HERO_MAX_W))
                                .mx_auto()
                                .child(full_body),
                        )
                        .into_any_element()
                };

                v_flex()
                    .flex_1()
                    .min_h_0()
                    .size_full()
                    .when_some(narrow_tabs, |d, bar| {
                        d.child(div().px(rems(m.gutter)).child(bar))
                    })
                    .child(body)
                    .into_any_element()
            }
        };

        let hint = self
            .page
            .as_ref()
            .and_then(|p| p.loads.status(p.visible_section()?))
            .and_then(|s| {
                irori_ui_bigpicture::page_loads::hint(
                    s,
                    c,
                    |this: &mut Self, cx| {
                        this.retry_section(cx);
                    },
                    cx,
                )
            });
        let wrapper = v_flex()
            .flex_1()
            .min_h_0()
            .size_full()
            .children(hint)
            .child(content);
        if irori_ui::style::reduce_motion(cx) {
            wrapper.into_any_element()
        } else {
            rise_in(
                SharedString::from(format!("bp-page-{key}-{view:?}")),
                wrapper,
                5.,
            )
        }
    }
}
