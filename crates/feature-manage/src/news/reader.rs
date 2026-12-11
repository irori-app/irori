//! Editorial native article readers for `Stores -> News`:
//! - `My games` split reader pane: clickable game pill, adaptive Play/Update/Stop/Install
//!   CTA, mute with undo toast, Steam CDN banner, and `Open original` capsule button.
//! - `Gaming news` full-width reader: sticky capsule action bar, editorial reading width
//!   cap (50 rem), tonal metadata strip, and on-demand Reader Mode rendering.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Styled as _, StyledImage as _, div, relative, rems,
};
use irori_core::UpdateRequest;
use irori_services::{FeedArticle, NewsKind};
use irori_ui::components::art_img;
use irori_ui::i18n::{t, t_args};
use irori_ui::rich_text::{
    prepare_html_news_cached, prepare_steam_news_cached, render_news_blocks,
};
use irori_ui::style::panel;
use irori_ui::surface::{hairline, hairline_color, icon_halo};
use irori_ui::toast::Toast;
use irori_ui::{Route, backend, hooks, models, navigate};

use super::my_games::{format_date, store_chip_label};
use super::{NewsSection, notice_strip, now_unix, tonal_badge};
use crate::common::backend_op;

/// Editorial reading column cap (rem) shared across My games and Gaming news readers.
const READER_MAX_WIDTH_REM: f32 = 50.;

impl NewsSection {
    pub(super) fn render_reader_pane(
        &self,
        selected_idx: Option<usize>,
        now_ts: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let primary = theme.primary;
        let Some(entry) = selected_idx.and_then(|i| self.my_games.snapshot.entries.get(i)) else {
            return panel(cx)
                .w_full()
                .p_8()
                .items_center()
                .justify_center()
                .gap_3()
                .child(icon_halo(IconName::Newspaper, primary, rems(2.2), cx))
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(t("manage.news.select_prompt")),
                )
                .into_any_element();
        };

        let prep = prepare_steam_news_cached(&entry.item.contents);
        let date = format_date(entry.item.date, now_ts);
        let meta = if !entry.item.author.trim().is_empty() && !date.is_empty() {
            format!("{date} · {}", entry.item.author.trim())
        } else if !date.is_empty() {
            date
        } else {
            entry.item.author.trim().to_string()
        };

        let lib = models(cx).library.read(cx);
        let is_playing = models(cx).statuses.read(cx).is_playing(&entry.game_id);
        let is_installed = lib
            .snapshot
            .get(&entry.game_id)
            .map(|g| g.is_installed)
            .unwrap_or(entry.is_installed);
        let has_update = lib.has_update(&entry.game_id);
        let game_id = entry.game_id.clone();
        let game_title = entry.title.clone();

        let action_btn = if is_playing {
            let stop_id = game_id.clone();
            Button::new("news-reader-stop")
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::CircleStop)
                .label(t("manage.news.action.stop"))
                .on_click(move |_, _, cx| {
                    let b = backend(cx);
                    let id = stop_id.clone();
                    irori_ui::run(cx, async move { b.stop(&id).await }).detach();
                })
        } else if is_installed && has_update && backend(cx).store_manages_installs(game_id.runner) {
            let upd_id = game_id.clone();
            let upd_title = game_title.clone();
            Button::new("news-reader-update")
                .small()
                .primary()
                .rounded_full()
                .icon(IconName::Download)
                .label(t("manage.news.action.update"))
                .on_click(move |_, _, cx| {
                    let id = upd_id.clone();
                    let title = upd_title.clone();
                    backend_op(cx, move |b| {
                        b.enqueue_update(id, title, UpdateRequest::default());
                    });
                })
        } else if is_installed {
            let play_id = game_id.clone();
            Button::new("news-reader-play")
                .small()
                .primary()
                .rounded_full()
                .icon(IconName::Play)
                .label(t("manage.news.action.play"))
                .on_click(move |_, window, cx| hooks::play_game(play_id.clone(), window, cx))
        } else {
            let inst_id = game_id.clone();
            Button::new("news-reader-install")
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::Download)
                .label(t("manage.news.action.install"))
                .on_click(move |_, window, cx| hooks::install_game(inst_id.clone(), window, cx))
        };

        let mute_id = game_id.clone();
        let mute_title = game_title.clone();
        let mute_view = cx.entity().downgrade();
        let mute_btn = Button::new("news-reader-mute")
            .small()
            .ghost()
            .rounded_full()
            .icon(IconName::EyeOff)
            .label(t("manage.news.mute"))
            .tooltip(t("manage.news.mute_tooltip"))
            .on_click(move |_, window, cx| {
                let id_mute = mute_id.clone();
                backend_op(cx, move |b| b.mute_news(&id_mute, true));
                let _ = mute_view.update(cx, |this, cx| this.reload_cached_my_games(window, cx));

                let undo_id = mute_id.clone();
                let undo_view = mute_view.clone();
                let notice = t_args("manage.news.muted_notice", &[("game", mute_title.as_str())]);
                Toast::info(notice)
                    .action(move |_, _, cx| {
                        let note = cx.entity().downgrade();
                        let id_restore = undo_id.clone();
                        let v_restore = undo_view.clone();
                        Button::new("news-undo-mute")
                            .xsmall()
                            .outline()
                            .rounded_full()
                            .icon(IconName::RotateCcw)
                            .label(t("manage.news.undo"))
                            .on_click(move |_, window, cx| {
                                let id_inner = id_restore.clone();
                                backend_op(cx, move |b| b.mute_news(&id_inner, false));
                                let _ = v_restore
                                    .update(cx, |this, cx| this.reload_cached_my_games(window, cx));
                                let _ = note.update(cx, |n, cx| n.dismiss(window, cx));
                            })
                    })
                    .autohide(true)
                    .push(window, cx);
            });

        let nav_id = game_id.clone();
        let (kind_tone, kind_label) = match entry.item.kind {
            NewsKind::PatchNotes => (theme.success, t("manage.news.filter.patches")),
            NewsKind::News => (theme.info, t("manage.news.filter.news")),
            NewsKind::Promo => (muted, t("manage.news.filter.promo")),
        };
        let badge = tonal_badge(kind_label, kind_tone, cx);
        let store_badge = tonal_badge(store_chip_label(entry.store, entry.via_steam), muted, cx);
        let source_footer = if entry.via_steam {
            t("manage.news.source_via_steam")
        } else {
            t("manage.news.source_steam")
        };
        let open_url = irori_ui::web_url(&entry.item.url);
        let open_btn = open_url.map(|url| {
            let tip = irori_ui::web_url_display(&url);
            let mut btn = Button::new("news-reader-open-original")
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::ExternalLink)
                .label(t("manage.news.open_original"));
            if let Some(dest) = tip {
                btn = btn.tooltip(dest);
            }
            btn.on_click(move |_, _, cx| cx.open_url(&url))
        });
        let border_line = hairline_color(cx);
        let hero_bg = kind_tone.opacity(if theme.mode.is_dark() { 0.11 } else { 0.08 });
        let hero_border = kind_tone.opacity(0.28);
        let hero_radius = theme.radius_lg;
        let body = render_news_blocks(
            &format!("stores-news:{}:{}", entry.app_id, entry.item.gid),
            &prep.blocks,
            rems(26.),
            Some(&self.images),
            Some(&self.news_video),
            cx,
        );

        let hero_header = v_flex()
            .debug_selector(|| "news-my-games-hero".into())
            .w_full()
            .gap_3()
            .p_4()
            .rounded(hero_radius)
            .bg(hero_bg)
            .border_1()
            .border_color(hero_border)
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Button::new("news-reader-game-link")
                                    .xsmall()
                                    .outline()
                                    .rounded_full()
                                    .icon(IconName::Gamepad2)
                                    .label(entry.title.clone())
                                    .on_click(move |_, _, cx| {
                                        navigate(Route::Game(nav_id.clone()), cx);
                                    }),
                            )
                            .child(badge)
                            .child(store_badge),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(action_btn)
                            .children(open_btn)
                            .child(mute_btn),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xl()
                            .font_semibold()
                            .line_height(relative(1.25))
                            .child(entry.item.title.clone()),
                    )
                    .when(!meta.is_empty(), |v| {
                        v.child(div().text_xs().text_color(muted).child(meta))
                    }),
            );

        let content = v_flex()
            .debug_selector(|| "news-my-games-reader-column".into())
            .w_full()
            .gap_4()
            .child(hero_header)
            .child(body)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .pt_3()
                    .border_t_1()
                    .border_color(border_line)
                    .child(div().text_xs().text_color(muted).child(source_footer)),
            );

        panel(cx)
            .w_full()
            .debug_selector(|| "news-my-games-reader-panel".into())
            .p_5()
            .child(content)
            .into_any_element()
    }

    pub(super) fn render_gaming_reader(
        &self,
        article: &FeedArticle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let primary = theme.primary;
        let info = theme.info;
        let radius = theme.radius_lg;
        let now_ts = now_unix();
        let date = if article.published_at > 0 {
            format_date(article.published_at, now_ts)
        } else {
            String::new()
        };
        let meta = if !article.author.is_empty() && !date.is_empty() {
            format!("{date} · {}", article.author)
        } else if !date.is_empty() {
            date
        } else {
            article.author.clone()
        };

        let resolved_image = self
            .gaming
            .reader_content
            .as_ref()
            .and_then(|c| c.image_url.as_deref())
            .or(article.image_url.as_deref());
        let banner = resolved_image
            .and_then(|url| art_img(url, 720, false, cx))
            .map(|img| {
                img.w_full()
                    .max_h(rems(24.))
                    .rounded(radius)
                    .object_fit(ObjectFit::Cover)
            });

        let open_url = irori_ui::web_url(&article.url);
        let body_html: &str = self
            .gaming
            .reader_content
            .as_ref()
            .map(|c| c.body_html.as_str())
            .unwrap_or(article.summary.as_str());
        let show_summary_note = !self.gaming.reader_loading
            && self
                .gaming
                .reader_content
                .as_ref()
                .is_some_and(|c| c.is_summary);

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
            let blocks = prepare_html_news_cached(body_html, resolved_image);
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
                .child(render_news_blocks(
                    &blocks_key,
                    &blocks,
                    rems(32.),
                    Some(&self.images),
                    Some(&self.news_video),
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

        // Sticky reader action bar stays pinned above the scroll container so
        // Back and Open in browser remain one click away at any scroll depth.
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
                    .gap_2p5()
                    .child(
                        Button::new("gaming-reader-back")
                            .small()
                            .outline()
                            .rounded_full()
                            .icon(IconName::ArrowLeft)
                            .label(t("manage.news.gaming.back"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.news_video
                                    .update(cx, |host, cx| host.stop(Some(window), cx));
                                this.gaming.selected_article = None;
                                this.gaming.reader_content = None;
                                this.gaming.reader_loading = false;
                                cx.notify();
                            })),
                    )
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
                    .label(t("manage.news.gaming.open_browser"));
                if let Some(dest) = tip {
                    btn = btn.tooltip(dest);
                }
                r.child(btn.on_click(move |_, _, cx| cx.open_url(&url)))
            });

        let reader_column = v_flex()
            .debug_selector(|| "gaming-reader-column".into())
            .w_full()
            .max_w(rems(READER_MAX_WIDTH_REM))
            .mx_auto()
            .gap_4()
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(tonal_badge(article.source_name.clone(), primary, cx))
                            .when(!meta.is_empty(), |r| {
                                r.child(div().text_xs().text_color(muted).child(meta))
                            }),
                    )
                    .child(
                        div()
                            .text_2xl()
                            .font_semibold()
                            .line_height(relative(1.25))
                            .child(article.title.clone()),
                    ),
            )
            .child(hairline(cx))
            .children(banner)
            .child(
                div()
                    .w_full()
                    .text_sm()
                    .line_height(relative(1.6))
                    .child(reader_body),
            );

        let reader_panel = panel(cx)
            .w_full()
            .debug_selector(|| "gaming-reader-panel".into())
            .p_6()
            .child(reader_column);

        v_flex()
            .size_full()
            .min_h_0()
            .gap_3()
            .child(sticky_bar)
            .child(
                div()
                    .id("gaming-news-reader-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .pr_1()
                    .child(v_flex().w_full().pb_6().child(reader_panel)),
            )
            .into_any_element()
    }
}
