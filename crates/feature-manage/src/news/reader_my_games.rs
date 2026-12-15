//! Editorial reader pane for `Stores -> News -> Updates` (`My games`):
//! - Full-bleed Hero Banner using `GameInfo::hero_art()` with smooth scrim
//!   (contained rounded card in Light theme), game shortcut pill, adaptive
//!   `Play` / `Update` / `Stop` / `Install` CTA, `Original` link, and `...`
//!   overflow (`Mute` with undo toast + `Mark unread`).
//! - Responsive 2-column body: rich article prose with heading scroll anchors
//!   on the left + sticky `In this post` TOC & `About` game rail on the right.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, canvas,
    div, linear_color_stop, linear_gradient, px, relative, rems,
};
use irori_core::{GameInfo, UpdateRequest};
use irori_ui::components::{ArtImage, art_image};
use irori_ui::i18n::{t, t_args};
use irori_ui::rich_text::{
    HeadingAnchorScroll, extract_headings, prepare_steam_news_cached,
    render_news_blocks_with_anchors,
};
use irori_ui::style::panel;
use irori_ui::surface::{hairline_color, icon_halo};
use irori_ui::toast::Toast;
use irori_ui::{Route, backend, hooks, models, navigate};

use super::my_games::{format_date, store_chip_label};
use super::reader_sidebar::{READER_RAIL_REM, render_about_game_card, render_toc_card};
use super::{NewsSection, badge_style};
use crate::common::backend_op;

/// Minimum reader pane width (rem) to show the 2-column prose + right rail layout.
const READER_TWO_COL_REM: f32 = 46.;

/// Aggregate playtime minutes and latest session timestamp across all copies of `game`.
fn aggregate_game_stats(
    cx: &gpui_kit::App,
    game_id: &irori_core::GameId,
) -> (Option<std::sync::Arc<GameInfo>>, u64, Option<String>) {
    let lib = models(cx).library.read(cx);
    let game = lib.snapshot.get(game_id).cloned();
    let copies = lib.snapshot.copies_of(game_id);
    let (mins, last) = if copies.is_empty() {
        (
            lib.playtime_minutes(game_id),
            lib.last_played(game_id).map(str::to_owned),
        )
    } else {
        let total = copies.iter().map(|c| lib.playtime_minutes(c)).sum();
        let latest = copies
            .iter()
            .filter_map(|c| lib.last_played(c))
            .max()
            .map(str::to_owned);
        (total, latest)
    };
    (game, mins, last)
}

impl NewsSection {
    pub(super) fn render_reader_pane(
        &self,
        selected_idx: Option<usize>,
        now_ts: u64,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let primary = theme.primary;
        let dark = theme.mode.is_dark();
        let foreground = theme.foreground;
        let secondary = theme.secondary;
        let hero_radius = theme.radius_lg;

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
        let headings = extract_headings(&prep.blocks);
        let date = format_date(entry.item.date, now_ts);
        let badge = irori_services::classify_news_badge(
            entry.item.kind,
            &entry.item.title,
            &entry.item.tags,
        );
        let (badge_tone, badge_label) = badge_style(badge, cx);
        let store_label = store_chip_label(entry.store, entry.via_steam);

        let mut meta_parts: Vec<String> = Vec::new();
        if !date.is_empty() {
            meta_parts.push(date);
        }
        if !entry.item.author.trim().is_empty() {
            meta_parts.push(entry.item.author.trim().to_owned());
        }
        meta_parts.push(badge_label.to_string());
        meta_parts.push(store_label.to_string());
        let meta = meta_parts.join(" · ");

        let (game_info, playtime_mins, last_played) = aggregate_game_stats(cx, &entry.game_id);
        let is_playing = models(cx).statuses.read(cx).is_playing(&entry.game_id);
        let is_installed = game_info
            .as_ref()
            .map(|g| g.is_installed)
            .unwrap_or(entry.is_installed);
        let has_update = models(cx).library.read(cx).has_update(&entry.game_id);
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

        let mute_id = game_id.clone();
        let mute_title = game_title.clone();
        let unread_gid = entry.item.gid.clone();
        let view_more = cx.entity().downgrade();
        let more_btn = Button::new("news-reader-more")
            .small()
            .outline()
            .rounded_full()
            .icon(IconName::Ellipsis)
            .tooltip(t("manage.news.more"))
            .accessibility_label(t("manage.news.more"))
            .dropdown_menu(move |mut menu, _, _| {
                let id_mute = mute_id.clone();
                let title_mute = mute_title.clone();
                let v_mute = view_more.clone();
                menu = menu.item(
                    PopupMenuItem::new(t_args(
                        "manage.news.mute_game",
                        &[("game", title_mute.as_str())],
                    ))
                    .icon(IconName::EyeOff)
                    .on_click(move |_, window, cx| {
                        let id_inner = id_mute.clone();
                        backend_op(cx, move |b| b.mute_news(&id_inner, true));
                        let _ =
                            v_mute.update(cx, |this, cx| this.reload_cached_my_games(window, cx));

                        let undo_id = id_mute.clone();
                        let undo_view = v_mute.clone();
                        let notice =
                            t_args("manage.news.muted_notice", &[("game", title_mute.as_str())]);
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
                                        let id_r = id_restore.clone();
                                        backend_op(cx, move |b| b.mute_news(&id_r, false));
                                        let _ = v_restore.update(cx, |this, cx| {
                                            this.reload_cached_my_games(window, cx)
                                        });
                                        let _ = note.update(cx, |n, cx| n.dismiss(window, cx));
                                    })
                            })
                            .autohide(true)
                            .push(window, cx);
                    }),
                );
                let gid_u = unread_gid.clone();
                let v_unread = view_more.clone();
                menu = menu.item(
                    PopupMenuItem::new(t("manage.news.mark_unread"))
                        .icon(IconName::Newspaper)
                        .on_click(move |_, _, cx| {
                            let _ = v_unread.update(cx, |this, cx| {
                                this.mark_update_unread(&gid_u, cx);
                            });
                        }),
                );
                menu
            });

        let hero_art = game_info
            .as_ref()
            .and_then(|g| g.hero_art())
            .map(|url| art_image(url, 960, false, cx));
        let has_hero_img = matches!(hero_art, Some(ArtImage::Ready(_)));
        let nav_id = game_id.clone();

        let scrim_base = gpui_kit::hsla(220. / 360., 0.28, 0.06, 1.0);
        let hero_fg = if has_hero_img {
            gpui_kit::hsla(0., 0., 0.98, 1.0)
        } else {
            foreground
        };
        let hero_sub_fg = if has_hero_img {
            gpui_kit::hsla(0., 0., 0.95, 0.80)
        } else {
            muted
        };
        let hero_fallback_bg = badge_tone.opacity(if dark { 0.11 } else { 0.08 });
        let border_line = hairline_color(cx);

        let game_pill_bg = if has_hero_img {
            scrim_base.opacity(0.62)
        } else {
            secondary.opacity(0.70)
        };
        let game_pill_border = if has_hero_img {
            gpui_kit::hsla(0., 0., 1., 0.22)
        } else {
            border_line
        };

        let mut hero_box = div()
            .debug_selector(|| "news-my-games-hero".into())
            .relative()
            .w_full()
            .min_h(rems(11.5))
            .overflow_hidden()
            .when(!dark, |el| {
                el.rounded(hero_radius).border_1().border_color(border_line)
            })
            .when(dark, |el| el.border_b_1().border_color(border_line))
            .bg(hero_fallback_bg);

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
                    linear_color_stop(scrim_base.opacity(0.24), 0.),
                    linear_color_stop(scrim_base.opacity(if dark { 0.95 } else { 0.88 }), 1.),
                )));
        }

        let hero_inner = v_flex()
            .relative()
            .w_full()
            .min_h(rems(11.5))
            .justify_end()
            .p_5()
            .gap_2p5()
            .child(
                h_flex()
                    .id("news-reader-game-link")
                    .cursor_pointer()
                    .self_start()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(game_pill_bg)
                    .border_1()
                    .border_color(game_pill_border)
                    .text_xs()
                    .font_semibold()
                    .text_color(hero_fg)
                    .child(Icon::new(IconName::Gamepad2).xsmall().text_color(hero_fg))
                    .child(entry.title.clone())
                    .on_click(move |_, _, cx| {
                        navigate(Route::Game(nav_id.clone()), cx);
                    }),
            )
            .child(
                div()
                    .text_xl()
                    .font_semibold()
                    .line_height(relative(1.22))
                    .text_color(hero_fg)
                    .child(entry.item.title.clone()),
            )
            .when(!meta.is_empty(), |v| {
                v.child(div().text_xs().text_color(hero_sub_fg).child(meta))
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .pt_1()
                    .child(action_btn)
                    .children(open_btn)
                    .child(more_btn),
            );

        hero_box = hero_box.child(hero_inner);

        let anchors = HeadingAnchorScroll {
            scroll: self.my_games_reader_scroll.clone(),
            offsets: Rc::clone(&self.my_games.heading_offsets),
        };
        let body_blocks = render_news_blocks_with_anchors(
            &format!("stores-news:{}:{}", entry.app_id, entry.item.gid),
            &prep.blocks,
            rems(26.),
            Some(&self.images),
            Some(&self.news_video),
            Some(&anchors),
            cx,
        );

        let view_toc = cx.entity().downgrade();
        let toc_card = render_toc_card(
            "my-games-reader",
            &headings,
            self.my_games.active_heading,
            self.my_games_reader_scroll.clone(),
            Rc::clone(&self.my_games.heading_offsets),
            move |block_idx, cx| {
                let _ = view_toc.update(cx, |this, cx| {
                    this.my_games.active_heading = Some(block_idx);
                    cx.notify();
                });
            },
            cx,
        );
        let about_card = render_about_game_card(
            game_id,
            &entry.title,
            game_info.as_deref(),
            playtime_mins,
            last_played.as_deref(),
            now_ts,
            cx,
        );

        let source_footer: SharedString = if entry.via_steam {
            t("manage.news.source_via_steam")
        } else {
            t("manage.news.source_steam")
        };

        let prose_col = v_flex()
            .debug_selector(|| "news-my-games-reader-column".into())
            .flex_1()
            .min_w_0()
            .gap_4()
            .child(body_blocks)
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

        let rail = v_flex()
            .w(rems(READER_RAIL_REM))
            .flex_shrink_0()
            .gap_3()
            .children(toc_card)
            .child(about_card);

        let measured_reader = self.reader_width.get();
        let two_col = measured_reader <= px(0.)
            || (measured_reader / window.rem_size()) >= READER_TWO_COL_REM;
        let reader_tracker = self.reader_width.clone();

        let body_section: AnyElement = if two_col {
            h_flex()
                .w_full()
                .items_start()
                .gap_6()
                .p_5()
                .child(prose_col)
                .child(rail)
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_5()
                .p_5()
                .child(prose_col)
                .child(rail.w_full())
                .into_any_element()
        };

        panel(cx)
            .debug_selector(|| "news-my-games-reader-panel".into())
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
            .child(body_section)
            .into_any_element()
    }
}
