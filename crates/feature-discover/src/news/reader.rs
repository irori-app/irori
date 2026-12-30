//! Editorial Reader Mode for `Stores -> News -> Press` (`Gaming news`) plus
//! shared sticky sidebar cards (`In this post` TOC & `About` game card) and
//! anchored rich-text block rendering used by both `Updates` and `Press`.

pub(super) mod sticky;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

fn format_last_played(rfc3339: &str, now_ts: u64) -> String {
    let trimmed = rfc3339.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        let ts = u64::try_from(dt.timestamp()).unwrap_or(0);
        if ts > 0 && now_ts.saturating_sub(ts) <= 30 * 86_400 {
            return irori_ui::dates::relative_time(ts, now_ts).to_string();
        }
    }
    irori_ui::dates::localized_day(trimmed)
}

fn format_about_playtime(minutes: u64) -> SharedString {
    let (h, m) = (minutes / 60, minutes % 60);
    if h == 0 {
        t_args(
            "manage.news.about.minutes",
            &[("minutes", &minutes.to_string())],
        )
    } else if m == 0 {
        t_args("manage.news.about.hours", &[("hours", &h.to_string())])
    } else {
        t_args(
            "manage.news.about.hours_minutes",
            &[("hours", &h.to_string()), ("minutes", &m.to_string())],
        )
    }
}
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Rems, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, point, px, relative, rems,
};
use irori_core::GameId;
use irori_services_discover::FeedArticle;
use irori_ui::components::Placeholder;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::hover_wash;
use irori_ui::theme::UiColors;
use irori_ui::{Route, navigate};
use irori_ui_dialogs::rich_text::{
    HeadingAnchorScroll, NewsBlock, NewsHeading, prepare_html_news_cached,
    render_news_blocks_with_anchors,
};

use super::gaming_cards::{format_press_time, source_badge_pill};
use super::widgets::{
    eid, hero_ink, is_wide, join_meta, open_original_btn, pill_btn, reader_body_layout,
    reader_hero_banner, reader_panel_shell, scrollable_pane,
};
use super::{NewsSection, notice_strip, now_unix};
use crate::common::{heading_xs, muted_xs, plain_tooltip, row_between};

const TOC_MAX_HEIGHT_REM: f32 = 14.5;
const READER_MAX_WIDTH_REM: f32 = 50.;
const READER_TOC_TWO_COL_REM: f32 = 54.;

fn sidebar_card(title: SharedString, cx: &App) -> Div {
    let theme = cx.theme();
    let c = UiColors::of(cx);
    let bg = if theme.mode.is_dark() {
        c.secondary.opacity(0.68)
    } else {
        c.bg
    };
    v_flex()
        .w_full()
        .p_3()
        .rounded(theme.radius_lg)
        .bg(bg)
        .border_1()
        .border_color(c.hairline)
        .child(heading_xs(title, cx))
}

pub(super) fn render_about_game_card(
    game_id: GameId,
    fallback_title: &str,
    playtime_minutes: u64,
    last_played: Option<&str>,
    now_ts: u64,
    cx: &mut App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let title: SharedString = fallback_title.to_owned().into();
    let playtime = if playtime_minutes == 0 {
        t_args("manage.news.about.hours", &[("hours", "0")])
    } else {
        format_about_playtime(playtime_minutes)
    };
    let last = last_played
        .map(|raw| format_last_played(raw, now_ts))
        .filter(|s| !s.is_empty())
        .map(SharedString::from)
        .unwrap_or_else(|| t("manage.news.about.never"));
    let stat = |icon, label: SharedString, value: SharedString| {
        row_between()
            .gap_2()
            .flex_wrap()
            .text_sm()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .text_color(c.muted)
                    .child(Icon::new(icon).small())
                    .child(label),
            )
            .child(div().font_medium().child(value))
    };
    let open_btn = pill_btn(
        "news-about-open-game",
        IconName::Gamepad2,
        t("manage.news.about.open_game"),
        false,
    )
    .w_full()
    .debug_selector(|| "news-about-open-game".into())
    .tooltip(title.clone())
    .on_click(move |_, _, cx| navigate(Route::Game(game_id.clone()), cx));

    v_flex()
        .w_full()
        .gap_2p5()
        .child(
            div()
                .text_lg()
                .font_bold()
                .child(t("manage.news.about.title")),
        )
        .child(stat(
            IconName::Clock,
            t("manage.news.about.time_played"),
            playtime,
        ))
        .child(stat(
            IconName::CalendarDays,
            t("manage.accounts.last_played"),
            last,
        ))
        .child(open_btn)
        .into_any_element()
}

impl NewsSection {
    fn reader_scroll_refs(
        &self,
        is_gaming: bool,
    ) -> (ScrollHandle, Rc<RefCell<HashMap<usize, Pixels>>>) {
        if is_gaming {
            (
                self.gaming_reader_scroll.clone(),
                Rc::clone(&self.gaming.heading_offsets),
            )
        } else {
            (
                self.my_games_reader_scroll.clone(),
                Rc::clone(&self.my_games.heading_offsets),
            )
        }
    }

    pub(super) fn render_anchored_blocks(
        &self,
        key: &str,
        blocks: &[NewsBlock],
        media_max_h: Rems,
        is_gaming: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (scroll, offsets) = self.reader_scroll_refs(is_gaming);
        let anchors = HeadingAnchorScroll { scroll, offsets };
        render_news_blocks_with_anchors(
            key,
            blocks,
            media_max_h,
            Some(&self.images),
            Some(&self.news_video),
            Some(&anchors),
            cx,
        )
    }

    pub(super) fn render_reader_toc(
        &self,
        is_gaming: bool,
        headings: &[NewsHeading],
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if headings.len() < 2 {
            return None;
        }
        let (scroll, offsets) = self.reader_scroll_refs(is_gaming);
        let (id_prefix, active_block) = if is_gaming {
            ("gaming-reader", self.gaming.active_heading)
        } else {
            ("my-games-reader", self.my_games.active_heading)
        };
        let c = UiColors::of(cx);
        let active_ink = legible(c.primary, &[c.bg, c.secondary], TEXT_CONTRAST, cx);
        let (hover_bg, radius, view) = (hover_wash(cx), cx.theme().radius, cx.entity().downgrade());

        let marker = sticky::track_section(
            is_gaming,
            active_block,
            scroll.clone(),
            Rc::clone(&offsets),
            cx,
        );
        let toc_scroll = if is_gaming {
            &self.gaming_toc_scroll
        } else {
            &self.my_games_toc_scroll
        };
        let list = v_flex()
            .id(eid(format!("{id_prefix}-toc-scroll")))
            .max_h(rems(TOC_MAX_HEIGHT_REM))
            .overflow_y_scroll()
            .track_scroll(toc_scroll)
            .w_full()
            .gap_0p5()
            .children(headings.iter().enumerate().map(|(pos, h)| {
                let block_idx = h.block_idx;
                let heading_tip = h.text.clone();
                let active = active_block.map_or(pos == 0, |a| a == block_idx);
                let (scroll_ref, offsets_ref, v) =
                    (scroll.clone(), Rc::clone(&offsets), view.clone());
                div()
                    .id(eid(format!("{id_prefix}-toc-{block_idx}")))
                    .debug_selector(move || format!("news-toc-item-{pos}"))
                    .flex_shrink_0()
                    .tooltip(move |window, cx| {
                        plain_tooltip(heading_tip.clone().into(), window, cx)
                    })
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .w_full()
                    .border_l_2()
                    .border_color(if active {
                        c.primary
                    } else {
                        c.primary.opacity(0.)
                    })
                    .pl(px(if h.level >= 3 { 20. } else { 10. }))
                    .pr_2()
                    .py_1p5()
                    .rounded(radius)
                    .text_xs()
                    .truncate()
                    .when(active, |el| {
                        el.bg(c.primary.opacity(0.14))
                            .font_semibold()
                            .text_color(active_ink)
                    })
                    .when(!active, |el| {
                        el.text_color(c.fg.opacity(0.84))
                            .hover(move |s| s.bg(hover_bg))
                    })
                    .on_click(move |_, _, cx| {
                        if let Some(&top) = offsets_ref.borrow().get(&block_idx) {
                            scroll_ref.set_offset(point(px(0.), -(top - px(16.)).max(px(0.))));
                        }
                        let _ = v.update(cx, |this, cx| {
                            if is_gaming {
                                this.gaming.active_heading = Some(block_idx);
                            } else {
                                this.my_games.active_heading = Some(block_idx);
                            }
                            cx.notify();
                        });
                    })
                    .child(h.text.clone())
            }));

        Some(
            sidebar_card(t("manage.news.toc.title"), cx)
                .debug_selector(|| "news-toc".into())
                .relative()
                .gap_2()
                .child(marker)
                .child(list)
                .into_any_element(),
        )
    }

    fn article_nav_btn(
        id: &'static str,
        icon: IconName,
        label: SharedString,
        target: Option<FeedArticle>,
        cx: &mut Context<Self>,
    ) -> Button {
        let mut btn = super::widgets::icon_btn(id, icon, label.clone())
            .ghost()
            .debug_selector(move || id.into())
            .disabled(target.is_none());
        if let Some(article) = target {
            btn = btn
                .tooltip(join_meta(&[label.as_ref(), &article.title]))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_gaming_article(article.clone(), window, cx)
                }));
        }
        btn
    }

    fn read_progress(&self, cx: &App) -> impl IntoElement + use<> {
        let c = UiColors::of(cx);
        let scroll = self.gaming_reader_scroll.clone();
        gpui_kit::canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let max = scroll.max_offset().y;
                if max > px(0.) {
                    let mut filled = bounds;
                    filled.size.width *= (-scroll.offset().y / max).clamp(0., 1.);
                    window.paint_quad(gpui_kit::fill(filled, c.primary));
                }
            },
        )
        .w_full()
        .h(rems(0.14))
    }

    fn press_rail(
        &self,
        article: &FeedArticle,
        headings: &[NewsHeading],
        wide: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.gaming.focus_mode {
            return None;
        }
        let mut rail = v_flex().gap_4().min_w_0();
        let mut any = false;
        if let Some(toc) = self.render_reader_toc(true, headings, cx) {
            rail = rail.child(toc);
            any = true;
        }
        if wide {
            if let Some((id, name)) = self.gaming.library_matches.get(&article.id) {
                let (game, minutes, last) = super::reader_my_games::aggregate_game_stats(cx, id);
                if let Some(url) = game.as_ref().and_then(|g| g.wide_cover_art()) {
                    rail = rail.child(
                        super::widgets::art_box(Some(url), 480, Some(&self.images), None, true, cx)
                            .w_full()
                            .h(rems(7.))
                            .rounded_md()
                            .overflow_hidden(),
                    );
                }
                rail = rail.child(render_about_game_card(
                    id.clone(),
                    name,
                    minutes,
                    last.as_deref(),
                    now_unix(),
                    cx,
                ));
                any = true;
            }
            for (pos, a) in self
                .gaming
                .articles
                .iter()
                .filter(|a| {
                    a.id != article.id
                        && self.gaming.relevance.related(article, a)
                        && self.gaming.relevance.visible(a, &self.gaming.prefs)
                })
                .take(3)
                .enumerate()
            {
                if pos == 0 {
                    rail = rail.child(heading_xs(t("manage.news.personal.related"), cx));
                }
                let item = a.clone();
                any = true;
                rail = rail.child(
                    h_flex()
                        .id(eid(format!("press-related-{pos}")))
                        .keyboard_focusable(cx)
                        .gap_2()
                        .cursor_pointer()
                        .items_center()
                        .child(
                            super::widgets::art_box(
                                a.image_url.as_deref(),
                                240,
                                Some(&self.images),
                                Some((IconName::Newspaper, rems(1.))),
                                true,
                                cx,
                            )
                            .w(rems(5.))
                            .h(rems(3.))
                            .rounded_md()
                            .overflow_hidden()
                            .flex_shrink_0(),
                        )
                        .child(
                            v_flex()
                                .min_w_0()
                                .flex_1()
                                .gap_1()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .line_clamp(3)
                                        .child(a.title.clone()),
                                )
                                .child(
                                    muted_xs(
                                        join_meta(&[
                                            &a.source_name,
                                            &format_press_time(a.published_at, now_unix()),
                                        ]),
                                        cx,
                                    )
                                    .truncate(),
                                ),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_gaming_article(item.clone(), window, cx)
                        })),
                );
            }
        }
        any.then(|| {
            let rail = rail.when(wide, |r| r.w(rems(18.)).flex_shrink_0());
            if wide && headings.len() >= 2 {
                sticky::pin(rail, &self.gaming_reader_scroll, "press-rail")
            } else {
                rail.into_any_element()
            }
        })
    }

    pub(super) fn render_gaming_reader(
        &self,
        article: &FeedArticle,
        prev_article: Option<FeedArticle>,
        next_article: Option<FeedArticle>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let time = format_press_time(article.published_at, now_unix());
        let rc = self.gaming.reader_content.as_ref();
        let body_html = rc.map_or(article.summary.as_str(), |r| r.body_html.as_str());
        let resolved_image = rc
            .and_then(|r| r.image_url.as_deref())
            .or(article.image_url.as_deref());
        let prepared = prepare_html_news_cached(body_html, resolved_image);
        let read_label = t_args(
            "manage.news.gaming.read_minutes",
            &[("minutes", &prepared.read_minutes.to_string())],
        );
        let meta = join_meta(&[&time, &article.author, read_label.as_ref()]);

        let hero_art = resolved_image.map(|url| art_image(url, 1920, false, cx));
        let has_hero_img = matches!(hero_art, Some(ArtImage::Ready(_)));
        let show_summary_note = !self.gaming.reader_loading && rc.is_some_and(|r| r.is_summary);

        let reader_body: AnyElement = if self.gaming.reader_loading && body_html.trim().is_empty() {
            v_flex()
                .gap_2p5()
                .child(muted_xs(t("manage.news.gaming.loading_article"), cx))
                .child(Placeholder::default().h(rems(8.)).w_full())
                .into_any_element()
        } else {
            let key = format!(
                "gaming-article:{}:{}",
                article.id,
                usize::from(rc.is_some())
            );
            let blocks = self.render_anchored_blocks(&key, &prepared.blocks, rems(32.), true, cx);
            v_flex()
                .w_full()
                .gap_3()
                .when(self.gaming.reader_loading, |v| {
                    v.child(muted_xs(t("manage.news.gaming.loading_article"), cx))
                })
                .child(blocks)
                .when(show_summary_note, |v| {
                    v.child(notice_strip(
                        IconName::Info,
                        c.info,
                        t("manage.news.gaming.reader_summary_note"),
                        cx,
                    ))
                })
                .into_any_element()
        };

        let back_btn = pill_btn(
            "gaming-reader-back",
            IconName::ArrowLeft,
            t("manage.news.gaming.back"),
            false,
        )
        .debug_selector(|| "gaming-reader-back".into())
        .tooltip(join_meta(&[t("manage.news.gaming.back").as_ref(), "Esc"]))
        .on_click(cx.listener(|this, _, window, cx| this.close_gaming_article(window, cx)));
        let steps = crate::common::segmented_track(cx)
            .border_0()
            .p_0()
            .child(Self::article_nav_btn(
                "gaming-reader-prev",
                IconName::ChevronLeft,
                t("manage.news.gaming.prev_article"),
                prev_article,
                cx,
            ))
            .child(Self::article_nav_btn(
                "gaming-reader-next",
                IconName::ChevronRight,
                t("manage.news.gaming.next_article"),
                next_article,
                cx,
            ));
        let nav = h_flex().items_center().gap_2().child(back_btn).child(steps);
        let focus = self.gaming.focus_mode;
        let focus_btn = super::widgets::icon_btn(
            "press-focus",
            if focus {
                IconName::Minimize
            } else {
                IconName::Maximize2
            },
            if focus {
                t("manage.news.personal.focus_off")
            } else {
                t("manage.news.personal.focus")
            },
        );
        let focus_btn = super::widgets::active_control(focus_btn, focus, cx)
            .debug_selector(|| "press-focus".into())
            .on_click(cx.listener(|this, _, _, cx| {
                this.gaming.focus_mode = !this.gaming.focus_mode;
                cx.notify();
            }));
        let reader_actions = h_flex()
            .items_center()
            .gap_2()
            .child(focus_btn)
            .when_some(irori_ui::web_url(&article.url), |r, url| {
                r.child(open_original_btn("gaming-reader-open", url, true))
            });

        let sticky_bar = row_between()
            .flex_shrink_0()
            .flex_wrap()
            .gap_2()
            .child(nav)
            .child(reader_actions);
        let (hero_fg, hero_sub_fg) = hero_ink(has_hero_img, 0.82, cx);
        let min_h = rems(if self.gaming.focus_mode || resolved_image.is_none() {
            7.5
        } else {
            (irori_ui::style::visible_size(window).height / window.rem_size() * 0.35)
                .clamp(12., 22.)
        });
        let hero_meta = h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(source_badge_pill(article, has_hero_img, cx))
            .child(div().text_xs().text_color(hero_sub_fg).child(meta))
            .children(self.render_article_lib_pill(
                "gaming-reader-lib-pill",
                &article.id,
                has_hero_img,
                cx,
            ));
        let hero_title = div()
            .max_w(rems(57.))
            .text_3xl()
            .font_semibold()
            .line_height(relative(1.24))
            .text_color(hero_fg)
            .child(article.title.clone());
        let hero_box = reader_hero_banner(
            min_h,
            c.secondary.opacity(0.65),
            hero_art,
            &self.images,
            v_flex().p_6().child(hero_meta).child(hero_title),
            cx,
        )
        .into_any_element();

        let wide = is_wide(&self.reader_width, READER_TOC_TWO_COL_REM, window);
        let prose_col = div()
            .debug_selector(|| "gaming-reader-column".into())
            .min_w_0()
            .text_base()
            .line_height(relative(1.65))
            .child(reader_body);
        let body_section = match self.press_rail(article, &prepared.headings, wide, cx) {
            Some(rail) => reader_body_layout(wide, rems(1.5), prose_col, rail, true),
            None => prose_col
                .w_full()
                .max_w(rems(READER_MAX_WIDTH_REM))
                .mx_auto()
                .p_6()
                .into_any_element(),
        };

        let reader_panel = reader_panel_shell(
            "gaming-reader-panel",
            self.reader_width.clone(),
            hero_box,
            body_section,
            cx,
        );
        let scroll_pane = scrollable_pane(
            "gaming-news-reader-scroll",
            &self.gaming_reader_scroll,
            true,
            v_flex().w_full().mx_auto().pb_6().child(reader_panel),
        )
        .flex_1()
        .w_full();

        let progress = self.read_progress(cx);
        v_flex()
            .size_full()
            .min_h_0()
            .gap_1()
            .child(sticky_bar.max_w(rems(88.)).mx_auto().w_full())
            .child(progress)
            .child(scroll_pane)
            .into_any_element()
    }
}
