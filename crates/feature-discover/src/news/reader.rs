//! Editorial Reader Mode for `Stores -> News -> Press` (`Gaming news`) plus
//! shared sticky sidebar cards (`In this post` TOC & `About` game card) and
//! anchored rich-text block rendering used by both `Updates` and `Press`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Rems, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, point, px, relative, rems,
};
use irori_core::{GameId, GameInfo};
use irori_services_discover::FeedArticle;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::dates::{localized_day, relative_time};
use irori_ui::i18n::{t, t_args};
use irori_ui::rich_text::{
    HeadingAnchorScroll, NewsBlock, NewsHeading, prepare_html_news_cached,
    render_news_blocks_with_anchors,
};
use irori_ui::style::{KeyboardFocusable as _, TEXT_CONTRAST, legible, max_h_scroll};
use irori_ui::surface::hover_wash;
use irori_ui::theme::UiColors;
use irori_ui::{Route, navigate};

use super::gaming_cards::{format_press_time, source_badge_pill};
use super::widgets::{
    art_box, eid, hero_ink, is_wide, join_meta, open_original_btn, pill_btn, reader_body_layout,
    reader_hero_banner, reader_panel_shell, scrollable_pane,
};
use super::{NewsSection, notice_strip, now_unix};
use crate::common::{heading_xs, muted_xs, row_between, title_sm};

pub(super) const READER_RAIL_REM: f32 = 15.5;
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

fn format_last_played(rfc3339: &str, now_ts: u64) -> String {
    let trimmed = rfc3339.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        let ts = u64::try_from(dt.timestamp()).unwrap_or(0);
        if ts > 0 && now_ts.saturating_sub(ts) <= 30 * 86_400 {
            return relative_time(ts, now_ts).to_string();
        }
    }
    localized_day(trimmed)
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

pub(super) fn render_about_game_card(
    game_id: GameId,
    fallback_title: &str,
    game: Option<&GameInfo>,
    playtime_minutes: u64,
    last_played: Option<&str>,
    now_ts: u64,
    cx: &mut App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let title: SharedString = game.map_or_else(
        || fallback_title.to_owned().into(),
        |g| g.title.clone().into(),
    );
    let developer = game
        .and_then(|g| g.developer.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let wide_art = art_box(
        game.and_then(|g| g.wide_cover_art()),
        480,
        None,
        Some((IconName::Gamepad2, rems(1.5))),
        false,
        cx,
    )
    .w_full()
    .h(rems(6.))
    .rounded(cx.theme().radius);

    let playtime_label = (playtime_minutes > 0).then(|| format_about_playtime(playtime_minutes));
    let last_played_label = last_played
        .map(|raw| format_last_played(raw, now_ts))
        .filter(|s| !s.is_empty());
    let has_last = last_played_label.is_some();
    let stats = (playtime_label.is_some() || has_last).then(|| {
        h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .text_xs()
            .text_color(c.muted)
            .when_some(playtime_label, |r, pt| {
                r.child(Icon::new(IconName::Clock).xsmall().text_color(c.muted))
                    .child(pt)
                    .when(has_last, |r| r.child("·"))
            })
            .children(last_played_label)
    });
    let open_btn = Button::new("news-about-open-game")
        .small()
        .outline()
        .rounded_full()
        .w_full()
        .label(t("manage.news.about.open_game"))
        .on_click(move |_, _, cx| navigate(Route::Game(game_id.clone()), cx));

    sidebar_card(t("manage.news.about.title"), cx)
        .gap_2p5()
        .child(wide_art)
        .child(
            v_flex()
                .gap_0p5()
                .child(title_sm(title))
                .when_some(developer, |v, dev| v.child(muted_xs(dev, cx).truncate())),
        )
        .children(stats)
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

        let list = v_flex()
            .w_full()
            .gap_0p5()
            .children(headings.iter().enumerate().map(|(pos, h)| {
                let block_idx = h.block_idx;
                let active = active_block.map_or(pos == 0, |a| a == block_idx);
                let (scroll_ref, offsets_ref, v) =
                    (scroll.clone(), Rc::clone(&offsets), view.clone());
                div()
                    .id(eid(format!("{id_prefix}-toc-{block_idx}")))
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .w_full()
                    .pl(px(if h.level >= 3 { 18. } else { 8. }))
                    .pr_2()
                    .py_1()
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

        let scroll_box = max_h_scroll(
            eid(format!("{id_prefix}-toc-scroll")),
            rems(TOC_MAX_HEIGHT_REM),
            list,
        );
        Some(
            sidebar_card(t("manage.news.toc.title"), cx)
                .gap_2()
                .child(scroll_box)
                .into_any_element(),
        )
    }

    fn article_nav_btn(
        id: &'static str,
        icon: IconName,
        target: Option<FeedArticle>,
        cx: &mut Context<Self>,
    ) -> Button {
        let mut btn = Button::new(id)
            .small()
            .outline()
            .rounded_full()
            .icon(icon)
            .disabled(target.is_none());
        if let Some(article) = target {
            btn = btn.tooltip(article.title.clone()).on_click(cx.listener(
                move |this, _, window, cx| this.open_gaming_article(article.clone(), window, cx),
            ));
        }
        btn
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

        let hero_art = resolved_image.map(|url| art_image(url, 960, false, cx));
        let has_hero_img = matches!(hero_art, Some(ArtImage::Ready(_)));
        let show_summary_note = !self.gaming.reader_loading && rc.is_some_and(|r| r.is_summary);

        let reader_body: AnyElement = if self.gaming.reader_loading && body_html.trim().is_empty() {
            v_flex()
                .gap_2p5()
                .child(muted_xs(t("manage.news.gaming.loading_article"), cx))
                .child(Skeleton::new().h(rems(8.)).w_full())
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
        .on_click(cx.listener(|this, _, window, cx| this.close_gaming_article(window, cx)));
        let nav = h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_2()
            .child(back_btn)
            .child(Self::article_nav_btn(
                "gaming-reader-prev",
                IconName::ArrowLeft,
                prev_article,
                cx,
            ))
            .child(Self::article_nav_btn(
                "gaming-reader-next",
                IconName::ArrowRight,
                next_article,
                cx,
            ))
            .child(
                muted_xs(article.title.clone(), cx)
                    .truncate()
                    .flex_1()
                    .min_w_0(),
            );
        let sticky_bar = row_between()
            .flex_shrink_0()
            .gap_3()
            .child(nav)
            .when_some(irori_ui::web_url(&article.url), |r, url| {
                r.child(open_original_btn("gaming-reader-open", url, true))
            });

        let (hero_fg, hero_sub_fg) = hero_ink(has_hero_img, 0.82, cx);
        let min_h = rems(if has_hero_img { 13. } else { 7.5 });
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
            .text_2xl()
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
            .text_sm()
            .line_height(relative(1.6))
            .child(reader_body);
        let body_section = match self.render_reader_toc(true, &prepared.headings, cx) {
            Some(toc) => {
                let rail = if wide {
                    div()
                        .w(rems(READER_RAIL_REM))
                        .flex_shrink_0()
                        .child(toc)
                        .into_any_element()
                } else {
                    toc
                };
                reader_body_layout(wide, rems(1.5), prose_col, rail, true)
            }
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
            v_flex().w_full().pb_6().child(reader_panel),
        )
        .flex_1()
        .w_full();

        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .child(sticky_bar)
            .child(scroll_pane)
            .into_any_element()
    }
}
