//! Game page News tab: developer patch notes and official Steam announcements
//! for any Steam game or auto-linked non-Steam game. Loads lazily when opened
//! and renders BBCode/HTML natively through `irori_ui_dialogs::rich_text`.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
    transparent_black,
};
use irori_core::{GameInfo, util::unix_now};
use irori_services_discover::{DiscoverServiceExt as _, GameNewsResult, NewsKind, SteamNewsItem};
use irori_ui::components::Placeholder;
use irori_ui::dates::calendar_date;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{TEXT_CONTRAST, legible, panel};
use irori_ui::surface::{hairline, hover_wash};
use irori_ui::theme::UiColors;
use irori_ui::{Route, backend, models, navigate};
use irori_ui_dialogs::rich_text::{prepare_steam_news_cached, render_news_blocks};

use super::ui::{
    between_row, chip_btn, ghost_icon_btn, load_failed, pill_shell, skeleton_lines, sm, tag_pill,
    trunc_xs, xs,
};
use super::{GamePage, InfoTab};
use crate::load::Load;

const NEWS_INITIAL: usize = 3;

fn format_news_date(ts: u64) -> String {
    let ts_i64 = i64::try_from(ts).unwrap_or(0);
    let now = unix_now() as i64;
    let days = (now - ts_i64).div_euclid(86_400);
    match days {
        0 => t("game.date.today").to_string(),
        1 => t("game.date.yesterday").to_string(),
        2..=6 => t_args("game.date.days_ago", &[("count", &days.to_string())]).to_string(),
        _ => match (
            chrono::DateTime::from_timestamp(ts_i64, 0),
            chrono::DateTime::from_timestamp(now, 0),
        ) {
            (Some(dt), Some(now_dt)) => {
                use chrono::Datelike as _;
                let date = dt.date_naive();
                calendar_date(date, date.year() != now_dt.date_naive().year())
            }
            _ => String::new(),
        },
    }
}

fn news_kind_badge(kind: NewsKind) -> Tag {
    let (tag, key) = match kind {
        NewsKind::PatchNotes => (Tag::success(), "game.news.kind_patch"),
        NewsKind::News => (Tag::info(), "game.news.kind_news"),
        NewsKind::Promo => (Tag::secondary(), "game.news.kind_promo"),
    };
    tag_pill(tag, t(key))
}

impl GamePage {
    pub(super) fn has_news_tab(&self, cx: &gpui_kit::App) -> bool {
        if !models(cx).settings.read(cx).app.news {
            return false;
        }
        self.game
            .as_ref()
            .is_some_and(|g| backend(cx).metadata.resolved_steam_app_id(g).is_some())
    }

    pub(super) fn load_news(&mut self, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !force && !matches!(self.news, Load::Idle | Load::Failed(_)) {
            return;
        }
        let Some(game) = self.game.clone() else {
            return;
        };
        self.news = Load::Loading;
        let b = backend(cx);
        let task = irori_ui::run(cx, async move { b.news_for_game(&game, force).await });
        self.spawn_task(
            task,
            |this, res, _, _| this.news = Load::from_result(res),
            window,
            cx,
        );
        cx.notify();
    }

    fn toggle_news_card(&mut self, gid: &str, cx: &mut Context<Self>) {
        if self.news_expanded.contains(gid) {
            self.news_expanded.clear();
        } else {
            self.news_expanded.clear();
            self.news_expanded.insert(gid.to_owned());
        }
        cx.notify();
    }

    pub(super) fn render_news(
        &mut self,
        game: &Arc<GameInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let hover = hover_wash(cx);
        let active_fg = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
        let followed = backend(cx).is_news_followed(game);
        let game_id = game.id();
        let filter = self.news_filter;

        let filter_pill = |id: &'static str, label: SharedString, target: Option<NewsKind>| {
            let active = filter == target;
            pill_shell(
                if active {
                    c.primary.opacity(0.18)
                } else {
                    transparent_black()
                },
                if active {
                    c.primary.opacity(0.45)
                } else {
                    transparent_black()
                },
            )
            .id(id)
            .px_2p5()
            .py_0p5()
            .text_xs()
            .font_medium()
            .cursor_pointer()
            .text_color(if active { active_fg } else { c.muted })
            .when(!active, |d| d.hover(move |s| s.bg(hover)))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.news_filter != target {
                    this.news_filter = target;
                    this.news_show_all = false;
                    this.news_expanded.clear();
                    cx.notify();
                }
            }))
            .child(label)
        };

        let follow_btn = Button::new("game-news-follow")
            .small()
            .rounded_full()
            .icon(if followed {
                IconName::Check
            } else {
                IconName::Plus
            })
            .label(t(if followed {
                "game.news.following"
            } else {
                "game.news.follow"
            }))
            .when_else(followed, |b| b.outline(), |b| b.ghost())
            .on_click(cx.listener(move |_, _, _, cx| {
                let b = backend(cx);
                if followed {
                    b.mute_news(&game_id, true);
                } else {
                    b.follow_news(&game_id, true);
                }
                cx.notify();
            }));

        let toolbar = between_row()
            .flex_wrap()
            .child(
                pill_shell(c.secondary.opacity(0.45), c.hairline)
                    .gap_0p5()
                    .p_0p5()
                    .child(filter_pill(
                        "game-news-all",
                        t("game.news.filter_all"),
                        None,
                    ))
                    .child(filter_pill(
                        "game-news-patches",
                        t("game.news.filter_patches"),
                        Some(NewsKind::PatchNotes),
                    ))
                    .child(filter_pill(
                        "game-news-general",
                        t("game.news.filter_news"),
                        Some(NewsKind::News),
                    )),
            )
            .child(
                h_flex().items_center().gap_1p5().child(follow_btn).child(
                    Button::new("game-news-refresh")
                        .small()
                        .outline()
                        .rounded_full()
                        .icon(IconName::RefreshCw)
                        .tooltip(t("game.news.refresh"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.load_news(true, window, cx);
                        })),
                ),
            );

        let body: AnyElement = match &self.news {
            Load::Idle | Load::Loading => v_flex()
                .gap_3()
                .child(Placeholder::default().h(rems(7.)).w_full())
                .child(Placeholder::default().h(rems(5.)).w_full())
                .into_any_element(),
            Load::Failed(err) => load_failed(
                "game-news-retry",
                Some(t("game.news.load_failed")),
                err.clone(),
                t("game.news.retry"),
                None,
                cx.listener(|this, _, window, cx| this.load_news(true, window, cx)),
                cx,
            ),
            Load::Ready(None) => sm(t("game.news.empty"), c.muted).into_any_element(),
            Load::Ready(Some(res)) => self.render_news_items(res, window, cx),
        };

        v_flex()
            .w_full()
            .gap_3()
            .child(toolbar)
            .child(body)
            .into_any_element()
    }

    fn render_news_items(
        &self,
        res: &GameNewsResult,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = UiColors::of(cx).muted;
        let filtered: Vec<&SteamNewsItem> = res
            .items
            .iter()
            .filter(|item| self.news_filter.is_none_or(|wanted| wanted == item.kind))
            .collect();

        let notice = if res.rate_limited {
            Some(t("game.news.rate_limited"))
        } else if res.offline {
            Some(t("game.news.offline_cached"))
        } else {
            None
        };

        if filtered.is_empty() {
            return v_flex()
                .gap_2()
                .when_some(notice, |v, msg| v.child(xs(msg, muted)))
                .child(sm(t("game.news.empty"), muted))
                .into_any_element();
        }

        let source_label = t(if res.via_steam {
            "game.news.via_steam"
        } else {
            "game.news.steam"
        });
        let total = filtered.len();
        let showing_all = self.news_show_all || total <= NEWS_INITIAL;
        let visible = if showing_all { total } else { NEWS_INITIAL };
        let toggle = (total > NEWS_INITIAL).then(|| {
            let label = if showing_all {
                t("game.news.show_less")
            } else {
                t_args("game.news.show_more", &[("count", &total.to_string())])
            };
            h_flex().w_full().justify_center().pt_1().child(
                Button::new("game-news-show-more")
                    .outline()
                    .small()
                    .rounded_full()
                    .icon(if showing_all {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    })
                    .label(label)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.news_show_all = !this.news_show_all;
                        cx.notify();
                    })),
            )
        });

        v_flex()
            .w_full()
            .gap_3()
            .when_some(notice, |v, msg| v.child(xs(msg, muted)))
            .children(
                filtered
                    .into_iter()
                    .take(visible)
                    .map(|item| self.render_news_card(item, source_label.clone(), window, cx)),
            )
            .children(toggle)
            .into_any_element()
    }

    fn render_news_card(
        &self,
        item: &SteamNewsItem,
        source_label: SharedString,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let hover = hover_wash(cx);
        let expanded = self.news_expanded.contains(&item.gid);
        let (gid_card, gid_btn) = (item.gid.clone(), item.gid.clone());
        let prep = prepare_steam_news_cached(&item.contents);
        let date = format_news_date(item.date);
        let author = item.author.trim();
        let meta = match (!date.is_empty(), !author.is_empty()) {
            (true, true) => format!("{date} · {author}"),
            (true, false) => date,
            (false, _) => author.to_string(),
        };
        let open_url = irori_ui::web_url(&item.url);
        let tone = if expanded { c.primary } else { c.muted };

        let header = between_row()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(news_kind_badge(item.kind))
                    .when(!meta.is_empty(), |r| r.child(trunc_xs(meta, c.muted))),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .flex_shrink_0()
                    .when_some(open_url, |r, url| {
                        r.child(
                            Button::new(ElementId::Name(format!("news-open-{}", item.gid).into()))
                                .xsmall()
                                .ghost()
                                .rounded_full()
                                .icon(IconName::ExternalLink)
                                .label(t("game.news.open_original"))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    cx.open_url(&url);
                                }),
                        )
                    })
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .py_0p5()
                            .rounded_full()
                            .text_xs()
                            .font_medium()
                            .text_color(tone)
                            .child(t(if expanded {
                                "game.news.collapse"
                            } else {
                                "game.news.read_more"
                            }))
                            .child(
                                Icon::new(if expanded {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .xsmall()
                                .text_color(tone),
                            ),
                    ),
            );

        let card_id = ElementId::Name(format!("news-card-{}", item.gid).into());
        let title_el = div()
            .when_else(expanded, |d| d.text_base(), |d| d.text_sm())
            .font_semibold()
            .child(item.title.clone());
        let card = panel(cx).id(card_id).w_full();
        if !expanded {
            return card
                .p_3p5()
                .gap_2()
                .cursor_pointer()
                .hover(move |s| s.bg(hover).border_color(c.primary.opacity(0.45)))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_news_card(&gid_card, cx)))
                .child(header)
                .child(title_el)
                .when(!prep.excerpt.trim().is_empty(), |card| {
                    card.child(xs(prep.excerpt.clone(), c.muted).line_clamp(2))
                })
                .into_any_element();
        }

        let content = render_news_blocks(
            &format!("game-news:{}:{}", self.id.key(), item.gid),
            &prep.blocks,
            rems(22.),
            Some(&self.image_cache),
            Some(&self.news_video),
            cx,
        );

        card.p_4()
            .gap_3()
            .border_color(c.primary.opacity(0.4))
            .child(
                v_flex()
                    .id(ElementId::Name(format!("news-header-{}", item.gid).into()))
                    .w_full()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_news_card(&gid_card, cx);
                    }))
                    .child(header)
                    .child(title_el),
            )
            .child(hairline(cx))
            .child(content)
            .child(
                between_row()
                    .pt_2()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(
                        chip_btn(
                            ElementId::Name(format!("news-toggle-{}", item.gid).into()),
                            Some(IconName::ChevronUp),
                            t("game.news.collapse"),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_news_card(&gid_btn, cx);
                        })),
                    )
                    .child(xs(source_label, c.muted)),
            )
            .into_any_element()
    }

    fn open_news_tab(&mut self, gid: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel == Some(super::GamePanel::Drawer) {
            super::info::set_pending_tab(self.id.clone(), InfoTab::News, cx);
            navigate(Route::Game(self.id.clone()), cx);
        } else {
            if let Some(gid) = gid {
                self.news_expanded.clear();
                self.news_expanded.insert(gid.to_owned());
            }
            self.jump_to_tab(InfoTab::News, window, cx);
        }
    }

    /// Compact capsule Steam news card rendered below `Details` in the Focus inspector.
    pub(super) fn render_focus_news_card(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.has_news_tab(cx) {
            return None;
        }
        if matches!(self.news, Load::Idle) {
            self.load_news(false, window, cx);
        }
        let (ink, c) = (self.ink, UiColors::of(cx));
        let hover_bg = hover_wash(cx);
        let is_drawer = self.panel == Some(super::GamePanel::Drawer);

        let body: AnyElement = match &self.news {
            Load::Idle | Load::Loading if is_drawer => return None,
            Load::Idle | Load::Loading => skeleton_lines(&[None, Some(12.)], rems(1.)),
            Load::Ready(Some(res)) if !res.items.is_empty() => {
                let item = &res.items[0];
                let date = format_news_date(item.date);
                let gid = item.gid.clone();
                v_flex()
                    .id(ElementId::Name("focus-news-item-0".into()))
                    .w_full()
                    .min_w_0()
                    .p_2p5()
                    .gap_1p5()
                    .rounded(rems(0.65))
                    .bg(c.secondary.opacity(0.55))
                    .border_1()
                    .border_color(c.hairline)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_1p5()
                            .child(news_kind_badge(item.kind))
                            .when(!date.is_empty(), |r| r.child(xs(date, ink.panel_muted))),
                    )
                    .child(
                        xs(item.title.clone(), ink.text)
                            .w_full()
                            .min_w_0()
                            .font_semibold()
                            .line_clamp(2),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.open_news_tab(Some(&gid), w, cx);
                    }))
                    .into_any_element()
            }
            _ => return None,
        };

        let all_btn = chip_btn("focus-news-all", None, t("game.news.filter_all"))
            .on_click(cx.listener(|this, _, w, cx| this.open_news_tab(None, w, cx)));
        let refresh_btn = ghost_icon_btn(
            "focus-news-refresh",
            IconName::RefreshCw,
            t("game.news.refresh"),
        )
        .on_click(cx.listener(|this, _, w, cx| this.load_news(true, w, cx)));

        Some(
            super::panel(ink.panel, cx)
                .id("focus-news-card")
                .debug_selector(|| "focus-news-card".into())
                .p_3p5()
                .gap_2p5()
                .child(
                    between_row()
                        .child(super::caption(t("game.news.latest_title"), ink.panel_muted))
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1()
                                .child(all_btn)
                                .child(refresh_btn),
                        ),
                )
                .child(body)
                .into_any_element(),
        )
    }
}
