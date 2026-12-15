//! Editorial Reader Mode view for `Stores -> News -> Press` (`Gaming news`):
//! sticky top bar (`Back`, `Prev`/`Next`, `Original`), Hero Banner with scrim,
//! reading-time estimate, passive `In library` pill, and sticky `In this post`
//! TOC rail when the extracted article has >= 2 headings.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, canvas,
    div, hsla, linear_color_stop, linear_gradient, px, relative, rems,
};
use irori_services::FeedArticle;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::i18n::{t, t_args};
use irori_ui::rich_text::{
    HeadingAnchorScroll, estimate_read_minutes, extract_headings, prepare_html_news_cached,
    render_news_blocks_with_anchors,
};
use irori_ui::style::panel;
use irori_ui::surface::hairline_color;

use super::gaming_cards::{format_press_time, render_library_pill, source_dot_color};
use super::reader_sidebar::{READER_RAIL_REM, render_toc_card};
use super::{NewsSection, notice_strip, now_unix};

/// Editorial reading column cap (rem) when there is no TOC sidebar.
const READER_MAX_WIDTH_REM: f32 = 50.;
/// Minimum width (rem) to render the 2-column prose + TOC layout.
const READER_TOC_TWO_COL_REM: f32 = 54.;

impl NewsSection {
    pub(super) fn render_gaming_reader(
        &self,
        article: &FeedArticle,
        prev_article: Option<FeedArticle>,
        next_article: Option<FeedArticle>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let info = theme.info;
        let foreground = theme.foreground;
        let secondary = theme.secondary;
        let dark = theme.mode.is_dark();
        let border_line = hairline_color(cx);
        let hero_radius = theme.radius_lg;
        let now_ts = now_unix();

        let time = format_press_time(article.published_at, now_ts);
        let body_html: &str = self
            .gaming
            .reader_content
            .as_ref()
            .map(|c| c.body_html.as_str())
            .unwrap_or(article.summary.as_str());
        let read_mins = estimate_read_minutes(body_html);
        let read_label = t_args(
            "manage.news.gaming.read_minutes",
            &[("minutes", &read_mins.to_string())],
        );
        let mut meta_parts: Vec<String> = Vec::new();
        if !time.is_empty() {
            meta_parts.push(time);
        }
        if !article.author.trim().is_empty() {
            meta_parts.push(article.author.trim().to_owned());
        }
        meta_parts.push(read_label.to_string());
        let meta: SharedString = meta_parts.join(" · ").into();

        let resolved_image = self
            .gaming
            .reader_content
            .as_ref()
            .and_then(|c| c.image_url.as_deref())
            .or(article.image_url.as_deref());
        let hero_art = resolved_image.map(|url| art_image(url, 960, false, cx));
        let has_hero_img = matches!(hero_art, Some(ArtImage::Ready(_)));

        let open_url = irori_ui::web_url(&article.url);
        let show_summary_note = !self.gaming.reader_loading
            && self
                .gaming
                .reader_content
                .as_ref()
                .is_some_and(|c| c.is_summary);

        let blocks = prepare_html_news_cached(body_html, resolved_image);
        let headings = extract_headings(&blocks);

        let anchors = HeadingAnchorScroll {
            scroll: self.gaming_reader_scroll.clone(),
            offsets: Rc::clone(&self.gaming.heading_offsets),
        };
        let reader_body: AnyElement = if self.gaming.reader_loading && body_html.trim().is_empty() {
            v_flex()
                .gap_2p5()
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t("manage.news.gaming.loading_article")),
                )
                .child(Skeleton::new().h(rems(8.)).w_full())
                .into_any_element()
        } else {
            let blocks_key = format!(
                "gaming-article:{}:{}",
                article.id,
                usize::from(self.gaming.reader_content.is_some())
            );
            v_flex()
                .w_full()
                .gap_3()
                .when(self.gaming.reader_loading, |v| {
                    v.child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t("manage.news.gaming.loading_article")),
                    )
                })
                .child(render_news_blocks_with_anchors(
                    &blocks_key,
                    &blocks,
                    rems(32.),
                    Some(&self.images),
                    Some(&self.news_video),
                    Some(&anchors),
                    cx,
                ))
                .when(show_summary_note, |v| {
                    v.child(notice_strip(
                        IconName::Info,
                        info,
                        t("manage.news.gaming.reader_summary_note"),
                        cx,
                    ))
                })
                .into_any_element()
        };

        let prev_tip = prev_article.as_ref().map(|a| a.title.clone());
        let next_tip = next_article.as_ref().map(|a| a.title.clone());
        let mut prev_btn = Button::new("gaming-reader-prev")
            .small()
            .outline()
            .rounded_full()
            .icon(IconName::ArrowLeft)
            .disabled(prev_article.is_none());
        if let Some(tip) = prev_tip {
            prev_btn = prev_btn.tooltip(tip);
        }
        if let Some(target) = prev_article {
            prev_btn = prev_btn.on_click(cx.listener(move |this, _, window, cx| {
                this.open_gaming_article(target.clone(), window, cx);
            }));
        }

        let mut next_btn = Button::new("gaming-reader-next")
            .small()
            .outline()
            .rounded_full()
            .icon(IconName::ArrowRight)
            .disabled(next_article.is_none());
        if let Some(tip) = next_tip {
            next_btn = next_btn.tooltip(tip);
        }
        if let Some(target) = next_article {
            next_btn = next_btn.on_click(cx.listener(move |this, _, window, cx| {
                this.open_gaming_article(target.clone(), window, cx);
            }));
        }

        let sticky_bar = h_flex()
            .flex_shrink_0()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("gaming-reader-back")
                            .small()
                            .outline()
                            .rounded_full()
                            .icon(IconName::ArrowLeft)
                            .label(t("manage.news.gaming.back"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_gaming_article(window, cx);
                            })),
                    )
                    .child(prev_btn)
                    .child(next_btn)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(article.title.clone()),
                    ),
            )
            .when_some(open_url, |r, url| {
                let tip = irori_ui::web_url_display(&url);
                let mut btn = Button::new("gaming-reader-open")
                    .small()
                    .primary()
                    .rounded_full()
                    .icon(IconName::ExternalLink)
                    .label(t("manage.news.open_original"));
                if let Some(dest) = tip {
                    btn = btn.tooltip(dest);
                }
                r.child(btn.on_click(move |_, _, cx| cx.open_url(&url)))
            });

        let scrim_base = hsla(220. / 360., 0.28, 0.06, 1.0);
        let dot_color = source_dot_color(&article.source_id);
        let hero_fg = if has_hero_img {
            hsla(0., 0., 0.98, 1.0)
        } else {
            foreground
        };
        let hero_sub_fg = if has_hero_img {
            hsla(0., 0., 0.95, 0.82)
        } else {
            muted
        };
        let lib_match = self.gaming.library_matches.get(&article.id).cloned();

        let mut hero_box = div()
            .relative()
            .w_full()
            .min_h(rems(if has_hero_img { 13. } else { 7.5 }))
            .overflow_hidden()
            .when(!dark, |el| {
                el.rounded(hero_radius).border_1().border_color(border_line)
            })
            .when(dark, |el| el.border_b_1().border_color(border_line))
            .bg(secondary.opacity(0.65));

        if let Some(ArtImage::Ready(img)) = hero_art {
            hero_box = hero_box
                .child(
                    img.image_cache(&self.images)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
                .child(div().absolute().inset_0().bg(linear_gradient(
                    180.,
                    linear_color_stop(scrim_base.opacity(0.22), 0.),
                    linear_color_stop(scrim_base.opacity(if dark { 0.95 } else { 0.88 }), 1.),
                )));
        }

        let hero_content = v_flex()
            .relative()
            .w_full()
            .min_h(rems(if has_hero_img { 13. } else { 7.5 }))
            .justify_end()
            .p_6()
            .gap_2p5()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .px_2p5()
                            .py_0p5()
                            .rounded_full()
                            .bg(if has_hero_img {
                                scrim_base.opacity(0.68)
                            } else {
                                secondary
                            })
                            .border_1()
                            .border_color(if has_hero_img {
                                hsla(0., 0., 1., 0.22)
                            } else {
                                border_line
                            })
                            .text_xs()
                            .font_semibold()
                            .text_color(hero_fg)
                            .child(div().w(px(7.)).h(px(7.)).rounded_full().bg(dot_color))
                            .child(article.source_name.clone()),
                    )
                    .child(div().text_xs().text_color(hero_sub_fg).child(meta))
                    .when_some(lib_match, |r, (gid, title)| {
                        r.child(render_library_pill(
                            "gaming-reader-lib-pill",
                            gid,
                            title,
                            has_hero_img,
                            cx,
                        ))
                    }),
            )
            .child(
                div()
                    .text_2xl()
                    .font_semibold()
                    .line_height(relative(1.24))
                    .text_color(hero_fg)
                    .child(article.title.clone()),
            );

        hero_box = hero_box.child(hero_content);

        let view_toc = cx.entity().downgrade();
        let toc_card = render_toc_card(
            "gaming-reader",
            &headings,
            self.gaming.active_heading,
            self.gaming_reader_scroll.clone(),
            Rc::clone(&self.gaming.heading_offsets),
            move |block_idx, cx| {
                let _ = view_toc.update(cx, |this, cx| {
                    this.gaming.active_heading = Some(block_idx);
                    cx.notify();
                });
            },
            cx,
        );

        let measured = self.reader_width.get();
        let wide = measured <= px(0.) || (measured / window.rem_size()) >= READER_TOC_TWO_COL_REM;
        let reader_tracker = self.reader_width.clone();

        let body_section: AnyElement = if let Some(toc) = toc_card {
            if wide {
                h_flex()
                    .w_full()
                    .items_start()
                    .gap_6()
                    .p_6()
                    .child(
                        div()
                            .debug_selector(|| "gaming-reader-column".into())
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .line_height(relative(1.6))
                            .child(reader_body),
                    )
                    .child(div().w(rems(READER_RAIL_REM)).flex_shrink_0().child(toc))
                    .into_any_element()
            } else {
                v_flex()
                    .w_full()
                    .gap_5()
                    .p_6()
                    .child(toc)
                    .child(
                        div()
                            .debug_selector(|| "gaming-reader-column".into())
                            .w_full()
                            .text_sm()
                            .line_height(relative(1.6))
                            .child(reader_body),
                    )
                    .into_any_element()
            }
        } else {
            div()
                .debug_selector(|| "gaming-reader-column".into())
                .w_full()
                .max_w(rems(READER_MAX_WIDTH_REM))
                .mx_auto()
                .p_6()
                .text_sm()
                .line_height(relative(1.6))
                .child(reader_body)
                .into_any_element()
        };

        let reader_panel = panel(cx)
            .debug_selector(|| "gaming-reader-panel".into())
            .relative()
            .w_full()
            .p_0()
            .gap_0()
            .overflow_hidden()
            .child(
                canvas(
                    move |bounds, window, _| {
                        if reader_tracker.replace(bounds.size.width) != bounds.size.width {
                            window.refresh();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(
                div()
                    .w_full()
                    .when(!dark, |d| d.px_3().pt_3())
                    .child(hero_box),
            )
            .child(body_section);

        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .child(sticky_bar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .id("gaming-news-reader-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.gaming_reader_scroll)
                            .pr_1()
                            .child(v_flex().w_full().pb_6().child(reader_panel)),
                    )
                    .vertical_scrollbar(&self.gaming_reader_scroll),
            )
            .into_any_element()
    }
}
