//! Top-bar Game Page tabs (`Overview`, `Achievements`, `News`, `Details`) and
//! inline tab dispatcher for [`PageView::Hero`].

use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use irori_core::GameInfo;
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::t;
use irori_ui::models;
use irori_ui_bigpicture::top_bar::{TopBarPlan, tab_strip, top_tab};

use crate::layout::Metrics;
use crate::model::GameState;
use crate::view::chrome::{active_kind, glyph};
use crate::view::{AchFocus, BigPictureView, Colors, GamePage, HeroZone, NewsFocus, PageView};

/// Active tab inside [`PageView::Hero`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum HeroTab {
    #[default]
    Overview,
    Achievements,
    News,
    Details,
}

impl GamePage {
    pub(crate) fn has_achievements(&self) -> bool {
        self.extras
            .achievement_list
            .as_deref()
            .is_some_and(|l| !l.is_empty())
            || self
                .extras
                .achievements
                .as_ref()
                .is_some_and(|a| a.total > 0)
    }

    pub(crate) fn has_news(&self, news_enabled: bool) -> bool {
        news_enabled
            && self
                .extras
                .news
                .as_ref()
                .is_some_and(|r| !r.items.is_empty())
    }

    pub(crate) fn available_tabs(&self, news_enabled: bool) -> Vec<HeroTab> {
        let mut tabs = vec![HeroTab::Overview];
        if self.has_achievements() {
            tabs.push(HeroTab::Achievements);
        }
        if self.has_news(news_enabled) {
            tabs.push(HeroTab::News);
        }
        tabs.push(HeroTab::Details);
        tabs
    }

    pub(crate) fn active_hero_tab(&self, news_enabled: bool) -> HeroTab {
        let tabs = self.available_tabs(news_enabled);
        if tabs.contains(&self.hero_tab) {
            self.hero_tab
        } else {
            HeroTab::Overview
        }
    }

    pub(crate) fn achievements_tab_badge(&self) -> Option<SharedString> {
        if let Some(list) = self.extras.achievement_list.as_deref()
            && !list.is_empty()
        {
            let unlocked = list.iter().filter(|a| a.is_unlocked()).count();
            return Some(SharedString::from(format!("{unlocked}/{}", list.len())));
        }
        self.extras
            .achievements
            .as_ref()
            .filter(|a| a.total > 0)
            .map(|a| SharedString::from(format!("{}/{}", a.unlocked, a.total)))
    }

    fn tab_badge(&self, tab: HeroTab) -> Option<SharedString> {
        match tab {
            HeroTab::Achievements => self.achievements_tab_badge(),
            HeroTab::News => {
                let count = self.extras.news.as_ref()?.items.len();
                (count > 0).then(|| count.to_string().into())
            }
            HeroTab::Overview | HeroTab::Details => None,
        }
    }

    pub(crate) fn select_hero_tab(&mut self, tab: HeroTab, focus_content: bool) {
        self.view = PageView::Hero;
        self.hero_tab = tab;
        match tab {
            HeroTab::Overview => {
                if focus_content || self.zone == HeroZone::TabContent {
                    self.zone = HeroZone::ActionBar;
                }
            }
            HeroTab::Achievements => {
                self.ach_focus = AchFocus::Grid;
                self.ach_ix = 0;
                self.ach_scroll
                    .scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
                self.zone = if focus_content {
                    HeroZone::TabContent
                } else {
                    HeroZone::TabBar
                };
            }
            HeroTab::News => {
                self.news_focus = NewsFocus::Reader;
                self.news_ix = 0;
                self.news_list_scroll.scroll_to_item(0);
                self.news_reader_scroll
                    .set_offset(gpui_kit::point(px(0.0), px(0.0)));
                self.zone = if focus_content {
                    HeroZone::TabContent
                } else {
                    HeroZone::TabBar
                };
            }
            HeroTab::Details => {
                self.zone = if focus_content {
                    HeroZone::TabContent
                } else {
                    HeroZone::TabBar
                };
            }
        }
    }

    pub(crate) fn enter_achievements(&mut self) {
        self.select_hero_tab(HeroTab::Achievements, true);
    }
}

impl HeroTab {
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Overview => "bp-page-tab-overview",
            Self::Achievements => "bp-page-tab-achievements",
            Self::News => "bp-page-tab-news",
            Self::Details => "bp-page-tab-details",
        }
    }

    fn label(self) -> SharedString {
        match self {
            Self::Overview => t("bigpicture.page.tab.overview"),
            Self::Achievements => t("bigpicture.page.tab.achievements"),
            Self::News => t("bigpicture.page.tab.news"),
            Self::Details => t("bigpicture.page.tab.details"),
        }
    }
}

impl BigPictureView {
    /// Labels and counts of the open page's tabs, `None` where it shows none.
    pub(crate) fn hero_tabs_shown(
        &self,
        cx: &App,
    ) -> Option<Vec<(SharedString, Option<SharedString>)>> {
        let page = self.page.as_ref()?;
        if self.show_log || page.view != PageView::Hero {
            return None;
        }
        let tabs = page.available_tabs(models(cx).settings.read(cx).app.news);
        (tabs.len() > 1).then(|| {
            tabs.into_iter()
                .map(|tab| (tab.label(), page.tab_badge(tab)))
                .collect()
        })
    }

    /// The page's tabs, inside the top bar or in the row below it.
    pub(crate) fn render_hero_tab_bar(
        &self,
        plan: &TopBarPlan,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.hero_tabs_shown(cx)?;
        let page = self.page.as_ref()?;
        let news_enabled = models(cx).settings.read(cx).app.news;
        let active_tab = page.active_hero_tab(news_enabled);
        let bar_focused = self.overlay.is_none() && page.zone == HeroZone::TabBar;
        let kind = active_kind(cx);

        let items = page
            .available_tabs(news_enabled)
            .into_iter()
            .map(|tab| {
                let selected = tab == active_tab;
                let badge = plan.badges.then(|| page.tab_badge(tab)).flatten();
                let state = (selected, bar_focused && selected);
                top_tab(tab.id(), tab.label(), badge, state, c)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(p) = this.page.as_mut() {
                            p.select_hero_tab(tab, true);
                            p.hero_scroll.set_offset(gpui_kit::point(px(0.0), px(0.0)));
                        }
                        this.focus.focus(window, cx);
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        let step = |id, input, delta, cx: &mut Context<Self>| {
            plan.glyphs.then(|| {
                div()
                    .id(id)
                    .flex_shrink_0()
                    .px_1()
                    .cursor_pointer()
                    .child(glyph(input, kind, c, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.step_hero_tab(delta, true, cx);
                        this.focus.focus(window, cx);
                    }))
                    .into_any_element()
            })
        };
        Some(tab_strip(
            "bp-hero-tab-bar",
            step("bp-hero-tab-prev", GamepadInput::PrevPage, -1, cx),
            items,
            step("bp-hero-tab-next", GamepadInput::NextPage, 1, cx),
        ))
    }

    pub(super) fn render_hero_tab_body(
        &mut self,
        game: &Arc<GameInfo>,
        state: GameState,
        c: Colors,
        m: Metrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let news_enabled = models(cx).settings.read(cx).app.news;
        let tab = self
            .page
            .as_ref()
            .map_or(HeroTab::Overview, |p| p.active_hero_tab(news_enabled));
        match tab {
            HeroTab::Overview => self.render_hero_overview(game, state, c, m, window, cx),
            HeroTab::Achievements => self.render_achievements_inline(c, m, window, cx),
            HeroTab::News => self.render_news_inline(game, c, m, window, cx),
            HeroTab::Details => self.render_details_tab(game, c, m, cx),
        }
    }

    pub(crate) fn step_hero_tab(
        &mut self,
        delta: isize,
        focus_content: bool,
        cx: &mut Context<Self>,
    ) {
        let news_enabled = models(cx).settings.read(cx).app.news;
        if let Some(p) = self.page.as_mut() {
            let tabs = p.available_tabs(news_enabled);
            if tabs.len() <= 1 {
                return;
            }
            let cur = p.active_hero_tab(news_enabled);
            let pos = tabs.iter().position(|t| *t == cur).unwrap_or(0);
            let next_ix = (pos as isize + delta).rem_euclid(tabs.len() as isize) as usize;
            let next = tabs.get(next_ix).copied().unwrap_or(HeroTab::Overview);
            p.select_hero_tab(next, focus_content);
            p.hero_scroll.set_offset(gpui_kit::point(px(0.0), px(0.0)));
        }
        cx.notify();
    }
}
