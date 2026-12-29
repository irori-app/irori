//! Top-bar Game Page tabs (`Overview`, `Achievements`, `News`, `Details`) and
//! inline tab dispatcher for [`PageView::Hero`].

use std::sync::Arc;

use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_core::GameInfo;
use irori_ui::gamepad::GamepadInput;
use irori_ui::i18n::t;
use irori_ui::models;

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
    pub(crate) fn has_achievement_list(&self) -> bool {
        self.extras
            .achievement_list
            .as_deref()
            .is_some_and(|l| !l.is_empty())
    }

    pub(crate) fn has_achievements(&self) -> bool {
        self.has_achievement_list()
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
        if self.dock_request.is_some() || self.has_achievements() {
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
            if self.ach_cache.total_count != list.len() || self.ach_cache.partial {
                return None;
            }
            let unlocked = self.ach_cache.unlocked_count;
            return Some(SharedString::from(format!("{unlocked}/{}", list.len())));
        }
        self.extras
            .achievements
            .as_ref()
            .filter(|a| !a.partial && a.total > 0 && a.unlocked <= a.total)
            .map(|a| SharedString::from(format!("{}/{}", a.unlocked, a.total)))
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
    /// Clean underline tab strip matching the Big Screen `Home | Library` bar.
    /// Rendered centered in `render_top_bar` on wide displays, or pinned right
    /// below the top bar on narrow displays.
    /// Reserve both flanks (brand + game, network + clock), shoulder keys and badges.
    pub(in crate::view) fn hero_tabs_fit(&self, m: Metrics, cx: &gpui_kit::App) -> bool {
        let Some(p) = self.page.as_ref() else {
            return false;
        };
        let tabs = p.available_tabs(models(cx).settings.read(cx).app.news);
        let labels = tabs
            .iter()
            .map(|tab| {
                tab.label()
                    .chars()
                    .map(|ch| if ch as u32 >= 0x2e80 { 1. } else { 0.61 })
                    .sum::<f32>()
                    + 2.
            })
            .sum::<f32>();
        m.width
            >= (38. + 2. * m.gutter + labels + 2.8 * tabs.len().saturating_sub(2) as f32).max(72.)
    }

    pub(crate) fn render_hero_tab_bar(
        &self,
        in_top_bar: bool,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let page = self.page.as_ref()?;
        let news_enabled = models(cx).settings.read(cx).app.news;
        let tabs = page.available_tabs(news_enabled);
        if tabs.len() <= 1 {
            return None;
        }
        let active_tab = page.active_hero_tab(news_enabled);
        let active_hero = self.overlay.is_none() && page.view == PageView::Hero;
        let bar_focused = active_hero && page.zone == HeroZone::TabBar;
        let kind = active_kind(cx);

        let ach_badge = page.achievements_tab_badge();
        let news_badge = page
            .extras
            .news
            .as_ref()
            .filter(|r| !r.items.is_empty())
            .map(|r| SharedString::from(r.items.len().to_string()));

        let items = tabs.into_iter().map(|tab| {
            let selected = tab == active_tab;
            let focused = bar_focused && selected;
            let badge = match tab {
                HeroTab::Achievements => ach_badge.clone(),
                HeroTab::News => news_badge.clone(),
                HeroTab::Overview | HeroTab::Details => None,
            };
            let badge_bg = if selected {
                c.primary.opacity(0.20)
            } else {
                c.foreground.opacity(0.08)
            };
            v_flex()
                .id(tab.id())
                .aria_label(tab.label())
                .role(Role::Tab)
                .aria_selected(selected)
                .min_w_0()
                .px_2p5()
                .py_1()
                .gap_1()
                .items_center()
                .justify_center()
                .rounded_md()
                .cursor_pointer()
                .text_base()
                .when(c.hearth && selected, |d| {
                    d.bg(c.popover).rounded(rems(0.38))
                })
                .when(focused, |d| {
                    d.bg(c.primary.opacity(0.16))
                        .border_1()
                        .border_color(c.primary.opacity(0.65))
                })
                .map(|d| {
                    if selected {
                        d.font_bold().text_color(c.foreground)
                    } else {
                        d.font_semibold()
                            .text_color(c.foreground.opacity(0.66))
                            .hover(|s| s.text_color(c.foreground))
                    }
                })
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .max_w_full()
                        .child(div().min_w_0().truncate().child(tab.label()))
                        .when_some(badge, |d, b| {
                            d.child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(badge_bg)
                                    .text_xs()
                                    .font_bold()
                                    .text_color(if selected {
                                        c.foreground
                                    } else {
                                        c.muted_foreground
                                    })
                                    .child(b),
                            )
                        }),
                )
                .child(
                    div()
                        .w(rems(1.5))
                        .h(px(3.0))
                        .rounded_full()
                        .bg(if selected {
                            c.primary
                        } else {
                            gpui_kit::transparent_black()
                        }),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(p) = this.page.as_mut() {
                        p.select_hero_tab(tab, true);
                        p.hero_scroll.set_offset(gpui_kit::point(px(0.0), px(0.0)));
                    }
                    this.resume_page_extras(cx);
                    this.focus.focus(window, cx);
                    cx.notify();
                }))
        });

        let strip = h_flex()
            .id("bp-hero-tab-bar")
            .debug_selector(|| "bp-hero-tab-bar".into())
            .role(Role::TabList)
            .max_w_full()
            .min_w_0()
            .justify_center()
            .h(rems(2.6))
            .px_1()
            .gap_1p5()
            .items_center()
            .child(
                div()
                    .id("bp-hero-tab-prev")
                    .flex_shrink_0()
                    .px_1()
                    .cursor_pointer()
                    .child(glyph(GamepadInput::PrevPage, kind, c, cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.step_hero_tab(-1, true, cx);
                        this.focus.focus(window, cx);
                    })),
            )
            .children(items)
            .child(
                div()
                    .id("bp-hero-tab-next")
                    .flex_shrink_0()
                    .px_1()
                    .cursor_pointer()
                    .child(glyph(GamepadInput::NextPage, kind, c, cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.step_hero_tab(1, true, cx);
                        this.focus.focus(window, cx);
                    })),
            );

        if in_top_bar {
            Some(strip.into_any_element())
        } else {
            Some(
                h_flex()
                    .id("bp-hero-tab-narrow-wrap")
                    .w_full()
                    .flex_shrink_0()
                    .justify_center()
                    .overflow_hidden()
                    .py_1()
                    .border_b_1()
                    .border_color(c.foreground.opacity(0.10))
                    .child(strip)
                    .into_any_element(),
            )
        }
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
        self.resume_page_extras(cx);
        cx.notify();
    }
}
