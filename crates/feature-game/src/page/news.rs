//! Game page News tab: developer patch notes and official Steam announcements
//! for any Steam game or auto-linked non-Steam game. Loads lazily when opened
//! and renders BBCode/HTML natively through `irori_ui::rich_text`.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
    transparent_black,
};
use irori_core::GameInfo;
use irori_services::{GameNewsResult, NewsKind, SteamNewsItem};
use irori_ui::dates::calendar_date;
use irori_ui::i18n::{t, t_args};
use irori_ui::rich_text::{prepare_steam_news_cached, render_news_blocks};
use irori_ui::style::{TEXT_CONTRAST, legible, panel};
use irori_ui::surface::{hairline_color, hover_wash};
use irori_ui::{Route, backend, models, navigate};

use super::{GamePage, InfoTab};
use crate::load::Load;

/// Maximum news items rendered initially in the News tab before "Show all".
const NEWS_INITIAL: usize = 3;

fn now_unix_i64() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn format_news_date(ts: u64) -> String {
    let ts_i64 = i64::try_from(ts).unwrap_or(0);
    let now = now_unix_i64();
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

impl GamePage {
    /// Whether this game should show the `News` tab (setting on and a Steam app
    /// is resolved on this game or a sibling copy).
    pub(super) fn has_news_tab(&self, cx: &gpui_kit::App) -> bool {
        if !models(cx).settings.read(cx).app.news {
            return false;
        }
        self.game
            .as_ref()
            .is_some_and(|g| backend(cx).resolved_steam_app_id(g).is_some())
    }

    /// Fetch official Steam announcements lazily when the News tab opens, or
    /// force a refresh when requested by the user.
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
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.news = Load::from_result(result);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Exclusive accordion toggle: expanding `gid` collapses any other open item;
    /// clicking the open item collapses it.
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
        let hairline = hairline_color(cx);
        let hover = hover_wash(cx);
        let (muted, primary, secondary, active_fg) = {
            let theme = cx.theme();
            let fg = legible(
                theme.primary,
                &[theme.background, theme.secondary],
                TEXT_CONTRAST,
                cx,
            );
            (theme.muted_foreground, theme.primary, theme.secondary, fg)
        };
        let followed = backend(cx).is_news_followed(game);
        let game_id = game.id();
        let filter = self.news_filter;

        let filter_pill = |id: &'static str, label: SharedString, target: Option<NewsKind>| {
            let active = filter == target;
            div()
                .id(id)
                .px_2p5()
                .py_0p5()
                .rounded_full()
                .text_xs()
                .font_medium()
                .cursor_pointer()
                .border_1()
                .when(active, |d| {
                    d.bg(primary.opacity(0.18))
                        .border_color(primary.opacity(0.45))
                        .text_color(active_fg)
                })
                .when(!active, |d| {
                    d.border_color(transparent_black())
                        .text_color(muted)
                        .hover(move |s| s.bg(hover))
                })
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

        let toolbar = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .gap_0p5()
                    .p_0p5()
                    .rounded_full()
                    .bg(secondary.opacity(0.45))
                    .border_1()
                    .border_color(hairline)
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
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child({
                        let label = if followed {
                            t("game.news.following")
                        } else {
                            t("game.news.follow")
                        };
                        let btn = Button::new("game-news-follow")
                            .small()
                            .rounded_full()
                            .icon(if followed {
                                IconName::Check
                            } else {
                                IconName::Plus
                            })
                            .label(label);
                        let btn = if followed { btn.outline() } else { btn.ghost() };
                        btn.on_click(cx.listener(move |_, _, _, cx| {
                            let b = backend(cx);
                            if followed {
                                b.mute_news(&game_id, true);
                            } else {
                                b.follow_news(&game_id, true);
                            }
                            cx.notify();
                        }))
                    })
                    .child(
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
                .child(Skeleton::new().h(rems(7.)).w_full())
                .child(Skeleton::new().h(rems(5.)).w_full())
                .into_any_element(),
            Load::Failed(err) => v_flex()
                .gap_2()
                .items_start()
                .child(div().text_sm().child(t("game.news.load_failed")))
                .child(div().text_xs().text_color(muted).child(err.clone()))
                .child(
                    Button::new("game-news-retry")
                        .small()
                        .outline()
                        .rounded_full()
                        .label(t("game.news.retry"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.load_news(true, window, cx);
                        })),
                )
                .into_any_element(),
            Load::Ready(None) => div()
                .text_sm()
                .text_color(muted)
                .child(t("game.news.empty"))
                .into_any_element(),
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
        let muted = cx.theme().muted_foreground;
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
                .when_some(notice, |v, msg| {
                    v.child(div().text_xs().text_color(muted).child(msg))
                })
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(t("game.news.empty")),
                )
                .into_any_element();
        }

        let source_label = if res.via_steam {
            t("game.news.via_steam")
        } else {
            t("game.news.steam")
        };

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
            .when_some(notice, |v, msg| {
                v.child(div().text_xs().text_color(muted).child(msg))
            })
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
        let hairline = hairline_color(cx);
        let hover = hover_wash(cx);
        let (muted, primary) = {
            let theme = cx.theme();
            (theme.muted_foreground, theme.primary)
        };
        let expanded = self.news_expanded.contains(&item.gid);
        let gid_card = item.gid.clone();
        let gid_btn = item.gid.clone();
        let prep = prepare_steam_news_cached(&item.contents);
        let date = format_news_date(item.date);
        let meta = if !item.author.trim().is_empty() && !date.is_empty() {
            format!("{date} · {}", item.author.trim())
        } else if !date.is_empty() {
            date
        } else {
            item.author.trim().to_string()
        };
        let open_url = irori_ui::web_url(&item.url);

        let badge = match item.kind {
            NewsKind::PatchNotes => Tag::success()
                .xsmall()
                .rounded_full()
                .child(t("game.news.kind_patch")),
            NewsKind::News => Tag::info()
                .xsmall()
                .rounded_full()
                .child(t("game.news.kind_news")),
            NewsKind::Promo => Tag::secondary()
                .xsmall()
                .rounded_full()
                .child(t("game.news.kind_promo")),
        };

        let header =
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(badge)
                        .when(!meta.is_empty(), |r| {
                            r.child(div().text_xs().text_color(muted).truncate().child(meta))
                        }),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .when_some(open_url, |r, url| {
                            r.child(
                                Button::new(ElementId::Name(
                                    format!("news-open-{}", item.gid).into(),
                                ))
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
                                .text_color(if expanded { primary } else { muted })
                                .child(if expanded {
                                    t("game.news.collapse")
                                } else {
                                    t("game.news.read_more")
                                })
                                .child(
                                    Icon::new(if expanded {
                                        IconName::ChevronUp
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .xsmall()
                                    .text_color(if expanded { primary } else { muted }),
                                ),
                        ),
                );

        if !expanded {
            return panel(cx)
                .id(ElementId::Name(format!("news-card-{}", item.gid).into()))
                .w_full()
                .p_3p5()
                .gap_2()
                .cursor_pointer()
                .hover(move |s| s.bg(hover).border_color(primary.opacity(0.45)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_news_card(&gid_card, cx);
                }))
                .child(header)
                .child(div().text_sm().font_semibold().child(item.title.clone()))
                .when(!prep.excerpt.trim().is_empty(), |card| {
                    card.child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .line_clamp(2)
                            .child(prep.excerpt.clone()),
                    )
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

        panel(cx)
            .id(ElementId::Name(format!("news-card-{}", item.gid).into()))
            .w_full()
            .p_4()
            .gap_3()
            .border_color(primary.opacity(0.4))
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
                    .child(div().text_base().font_semibold().child(item.title.clone())),
            )
            .child(div().w_full().h(gpui_kit::px(1.)).bg(hairline))
            .child(content)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .pt_2()
                    .border_t_1()
                    .border_color(hairline)
                    .child(
                        Button::new(ElementId::Name(format!("news-toggle-{}", item.gid).into()))
                            .xsmall()
                            .outline()
                            .rounded_full()
                            .icon(IconName::ChevronUp)
                            .label(t("game.news.collapse"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_news_card(&gid_btn, cx);
                            })),
                    )
                    .child(div().text_xs().text_color(muted).child(source_label)),
            )
            .into_any_element()
    }

    /// Compact capsule Steam news card rendered below `Details` in the Focus
    /// inspector column. Auto-loads from the on-disk cache (or once off the UI
    /// thread on first visit) when `app.news` is enabled.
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
        let ink = self.ink;
        let theme = cx.theme();
        let hairline = irori_ui::surface::hairline_color(cx);
        let item_bg = theme.secondary.opacity(0.55);
        let hover_bg = irori_ui::surface::hover_wash(cx);

        let is_drawer = self.panel == Some(super::GamePanel::Drawer);
        let game_id = self.id.clone();

        let body: AnyElement = match &self.news {
            Load::Idle | Load::Loading if is_drawer => return None,
            Load::Idle | Load::Loading => v_flex()
                .w_full()
                .gap_2()
                .child(Skeleton::new().h_4().w_full())
                .child(Skeleton::new().h_4().w(rems(12.)))
                .into_any_element(),
            Load::Ready(Some(res)) if !res.items.is_empty() => {
                let item = &res.items[0];
                let date = format_news_date(item.date);
                let badge = match item.kind {
                    NewsKind::PatchNotes => Tag::success()
                        .xsmall()
                        .rounded_full()
                        .child(t("game.news.kind_patch")),
                    NewsKind::News => Tag::info()
                        .xsmall()
                        .rounded_full()
                        .child(t("game.news.kind_news")),
                    NewsKind::Promo => Tag::secondary()
                        .xsmall()
                        .rounded_full()
                        .child(t("game.news.kind_promo")),
                };
                let gid = item.gid.clone();
                let open_id = game_id.clone();
                v_flex()
                    .id(ElementId::Name("focus-news-item-0".into()))
                    .w_full()
                    .min_w_0()
                    .p_2p5()
                    .gap_1p5()
                    .rounded(rems(0.65))
                    .bg(item_bg)
                    .border_1()
                    .border_color(hairline)
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_1p5()
                            .child(badge)
                            .when(!date.is_empty(), |r| {
                                r.child(div().text_xs().text_color(ink.panel_muted).child(date))
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_xs()
                            .font_semibold()
                            .text_color(ink.text)
                            .line_clamp(2)
                            .child(item.title.clone()),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if is_drawer {
                            super::info::set_pending_tab(open_id.clone(), InfoTab::News, cx);
                            navigate(Route::Game(open_id.clone()), cx);
                        } else {
                            this.news_expanded.clear();
                            this.news_expanded.insert(gid.clone());
                            this.jump_to_tab(InfoTab::News, w, cx);
                        }
                    }))
                    .into_any_element()
            }
            _ => return None,
        };

        let all_btn = Button::new("focus-news-all")
            .xsmall()
            .outline()
            .rounded_full()
            .label(t("game.news.filter_all"))
            .on_click(cx.listener(move |this, _, w, cx| {
                if is_drawer {
                    super::info::set_pending_tab(game_id.clone(), InfoTab::News, cx);
                    navigate(Route::Game(game_id.clone()), cx);
                } else {
                    this.jump_to_tab(InfoTab::News, w, cx);
                }
            }));
        let refresh_btn = Button::new("focus-news-refresh")
            .xsmall()
            .ghost()
            .rounded_full()
            .icon(IconName::RefreshCw)
            .tooltip(t("game.news.refresh"))
            .on_click(cx.listener(|this, _, w, cx| this.load_news(true, w, cx)));

        Some(
            super::panel(ink.panel, cx)
                .id("focus-news-card")
                .debug_selector(|| "focus-news-card".into())
                .p_3p5()
                .gap_2p5()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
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
