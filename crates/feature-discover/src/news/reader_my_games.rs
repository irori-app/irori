//! Editorial reader pane for `Stores -> News -> Updates` (`My games`):
//! - Full-bleed Hero Banner using `GameInfo::hero_art()` with smooth scrim
//!   (contained rounded card in Light theme), game shortcut pill, adaptive
//!   `Play` / `Update` / `Stop` / `Install` CTA, `Original` link, and `...`
//!   overflow (`Mute` with undo toast + `Mark unread`).
//! - Responsive 2-column body: rich article prose with heading scroll anchors
//!   on the left + sticky `In this post` TOC & `About` game rail on the right.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, relative, rems,
};
use irori_core::{GameId, GameInfo, UpdateRequest};
use irori_services_discover::DiscoverServiceExt as _;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{KeyboardFocusable as _, panel};
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;
use irori_ui::toast::Toast;
use irori_ui::{Route, backend, hooks, models, navigate};
use irori_ui_dialogs::rich_text::prepare_steam_news_cached;

use super::my_games::{format_date, store_chip_label};
use super::reader::render_about_game_card;
use super::widgets::{
    hero_ink, icon_btn, is_wide, join_meta, menu_item, open_original_btn, pill_btn,
    reader_body_layout, reader_hero_banner, reader_panel_shell,
};
use super::{NewsSection, badge_style};
use crate::common::{backend_op, muted_sm, plain_tooltip};

const READER_TWO_COL_REM: f32 = 51.;

pub(super) fn aggregate_game_stats(
    cx: &App,
    game_id: &GameId,
) -> (Option<std::sync::Arc<GameInfo>>, u64, Option<String>) {
    let lib = models(cx).library.read(cx);
    let game = lib.snapshot.get(game_id).cloned();
    let copies = lib.snapshot.copies_of(game_id);
    let ids = if copies.is_empty() {
        std::slice::from_ref(game_id)
    } else {
        copies
    };
    let mins = ids.iter().map(|c| lib.playtime_minutes(c)).sum();
    let last = ids
        .iter()
        .filter_map(|c| lib.last_played(c))
        .max()
        .map(str::to_owned);
    (game, mins, last)
}

impl NewsSection {
    fn mute_game_with_undo(
        &mut self,
        id: GameId,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id_mute = id.clone();
        backend_op(cx, move |b| b.mute_news(&id_mute, true));
        self.reload_cached_my_games(window, cx);
        let view = cx.entity().downgrade();
        let undo_tip = t_args("manage.news.unmute_game", &[("game", title)]);
        Toast::info(t_args("manage.news.muted_notice", &[("game", title)]))
            .action(move |_, _, cx| {
                let note = cx.entity().downgrade();
                let (id_r, v_r) = (id.clone(), view.clone());
                Button::new("news-undo-mute")
                    .small()
                    .outline()
                    .rounded_full()
                    .icon(IconName::RotateCcw)
                    .label(t("manage.news.undo"))
                    .tooltip(undo_tip.clone())
                    .on_click(move |_, window, cx| {
                        let id_inner = id_r.clone();
                        backend_op(cx, move |b| b.mute_news(&id_inner, false));
                        let _ = v_r.update(cx, |this, cx| this.reload_cached_my_games(window, cx));
                        let _ = note.update(cx, |n, cx| n.dismiss(window, cx));
                    })
            })
            .autohide(true)
            .push(window, cx);
    }

    fn update_actions(
        &self,
        entry: &irori_services_discover::GameNewsEntry,
        game_info: Option<&GameInfo>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_playing = models(cx).statuses.read(cx).is_playing(&entry.game_id);
        let is_installed = game_info.map_or(entry.is_installed, |g| g.is_installed);
        let has_update = models(cx).library.read(cx).has_update(&entry.game_id);
        let (game_id, game_title) = (entry.game_id.clone(), entry.title.clone());

        let can_update =
            is_installed && has_update && backend(cx).store_manages_installs(&game_id.runner);
        let (btn_id, btn_icon, btn_label, btn_primary) = if is_playing {
            (
                "news-reader-stop",
                IconName::CircleStop,
                t("manage.news.action.stop"),
                false,
            )
        } else if can_update {
            (
                "news-reader-update",
                IconName::Download,
                t("manage.news.action.update"),
                true,
            )
        } else if is_installed {
            (
                "news-reader-play",
                IconName::Play,
                t("manage.news.action.play"),
                true,
            )
        } else {
            (
                "news-reader-install",
                IconName::Download,
                t("manage.news.action.install"),
                false,
            )
        };
        let action_tip = join_meta(&[btn_label.as_ref(), &game_title]);
        let (act_id, act_title) = (game_id.clone(), game_title.clone());
        let action_btn = pill_btn(btn_id, btn_icon, btn_label, btn_primary)
            .tooltip(action_tip)
            .debug_selector(move || btn_id.into())
            .on_click(move |_, window, cx| {
                let id = act_id.clone();
                if is_playing {
                    let b = backend(cx);
                    irori_ui::run(cx, async move { b.stop(&id).await }).detach();
                } else if can_update {
                    let title = act_title.clone();
                    backend_op(cx, move |b| {
                        b.enqueue_update(id, title, UpdateRequest::default())
                    });
                } else if is_installed {
                    hooks::play_game(id, window, cx);
                } else {
                    hooks::install_game(id, window, cx);
                }
            });

        let open_btn = irori_ui::web_url(&entry.item.url)
            .map(|url| open_original_btn("news-reader-open-original", url, false));

        let (mute_id, mute_title, unread_gid, view_more) = (
            game_id.clone(),
            game_title,
            entry.item.gid.clone(),
            cx.entity().downgrade(),
        );
        let unread = self
            .news_state
            .is_update_unread(entry.item.date, &entry.item.gid);
        let more_btn = icon_btn(
            "news-reader-more",
            IconName::Ellipsis,
            t("manage.news.more"),
        )
        .debug_selector(|| "news-reader-more".into())
        .dropdown_menu(move |menu, _, _| {
            let (id_m, title_m, gid_u) = (mute_id.clone(), mute_title.clone(), unread_gid.clone());
            menu.item(menu_item(
                t_args("manage.news.mute_game", &[("game", title_m.as_str())]),
                Some(IconName::EyeOff),
                None,
                &view_more,
                move |this, window, cx| {
                    this.mute_game_with_undo(id_m.clone(), &title_m, window, cx)
                },
            ))
            .item(menu_item(
                if unread {
                    t("manage.news.mark_read")
                } else {
                    t("manage.news.mark_unread")
                },
                Some(IconName::Newspaper),
                None,
                &view_more,
                move |this, _, cx| {
                    if unread && this.my_games.unread_only {
                        this.my_games.reading_unread = Some(gid_u.clone());
                    }
                    this.set_update_read(&gid_u, unread, cx)
                },
            ))
        });

        h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .pt_1()
            .child(action_btn)
            .children(open_btn)
            .child(more_btn)
            .into_any_element()
    }

    pub(super) fn render_reader_pane(
        &self,
        selected_idx: Option<usize>,
        now_ts: u64,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let dark = cx.theme().mode.is_dark();

        let Some(entry) = selected_idx.and_then(|i| self.my_games.snapshot.entries.get(i)) else {
            return panel(cx)
                .w_full()
                .p_8()
                .items_center()
                .justify_center()
                .gap_3()
                .child(icon_halo(IconName::Newspaper, c.primary, rems(2.2), cx))
                .child(muted_sm(t("manage.news.select_prompt"), cx))
                .into_any_element();
        };

        let prep = prepare_steam_news_cached(&entry.item.contents);
        let date = format_date(entry.item.date, now_ts);
        let badge = irori_services_discover::classify_news_badge(
            entry.item.kind,
            &entry.item.title,
            &entry.item.tags,
        );
        let (badge_tone, badge_label) = badge_style(badge, cx);
        let store_label = store_chip_label(entry.store.clone(), entry.via_steam);
        let duration = t_args(
            "manage.news.gaming.read_minutes",
            &[("minutes", &prep.read_minutes.max(1).to_string())],
        );
        let meta = join_meta(&[
            &date,
            &entry.item.author,
            duration.as_ref(),
            store_label.as_ref(),
        ]);

        let (game_info, playtime_mins, last_played) = aggregate_game_stats(cx, &entry.game_id);
        let actions = self.update_actions(entry, game_info.as_deref(), cx);
        let game_id = entry.game_id.clone();
        let hero_art = game_info
            .as_ref()
            .and_then(|g| g.hero_art())
            .map(|url| art_image(url, 1920, false, cx));
        let has_hero_img = matches!(hero_art, Some(ArtImage::Ready(_)));
        let (hero_fg, _) = hero_ink(has_hero_img, 0.85, cx);
        let nav_id = game_id.clone();
        let tip = join_meta(&[t("manage.news.about.open_game").as_ref(), &entry.title]);
        let game_link = div()
            .id("news-reader-game-link")
            .keyboard_focusable(cx)
            .tooltip(move |window, cx| plain_tooltip(tip.clone(), window, cx))
            .cursor_pointer()
            .max_w_full()
            .truncate()
            .self_start()
            .text_lg()
            .font_semibold()
            .text_color(hero_fg)
            .child(entry.title.clone())
            .on_click(move |_, _, cx| navigate(Route::Game(nav_id.clone()), cx));
        let roomy = is_wide(&self.reader_width, 57., window);
        let title = v_flex()
            .min_w_0()
            .when(roomy, |v| v.flex_1())
            .when(!roomy, |v| v.w_full())
            .gap_1()
            .child(game_link)
            .child(
                div()
                    .text_size(rems(if roomy { 2.0 } else { 1.5 }))
                    .font_bold()
                    .line_height(relative(1.14))
                    .text_color(hero_fg)
                    .child(entry.item.title.clone()),
            );
        let hero_inner = v_flex().p_5().child(
            h_flex()
                .w_full()
                .items_end()
                .justify_between()
                .gap_3()
                .when(!roomy, |v| v.flex_col().items_start())
                .child(title)
                .child(actions),
        );
        let height = irori_ui::style::visible_size(window).height / window.rem_size();
        let hero_box = reader_hero_banner(
            rems(if has_hero_img {
                (height * 0.36).clamp(10., 22.)
            } else {
                7.
            }),
            badge_tone.opacity(if dark { 0.11 } else { 0.08 }),
            hero_art,
            &self.images,
            hero_inner,
            cx,
        )
        .debug_selector(|| "news-my-games-hero".into())
        .into_any_element();

        let body_blocks = self.render_anchored_blocks(
            &format!("stores-news:{}:{}", entry.app_id, entry.item.gid),
            &prep.blocks,
            rems(26.),
            false,
            cx,
        );
        let toc_card = self.render_reader_toc(false, &prep.headings, cx);
        let about_card = render_about_game_card(
            game_id,
            &entry.title,
            playtime_mins,
            last_played.as_deref(),
            now_ts,
            cx,
        );
        let prose_col = v_flex()
            .debug_selector(|| "news-my-games-reader-column".into())
            .text_base()
            .line_height(relative(1.6))
            .gap_3()
            .child(
                h_flex()
                    .gap_2p5()
                    .items_center()
                    .flex_wrap()
                    .text_sm()
                    .child(
                        div()
                            .font_semibold()
                            .text_color(badge_tone)
                            .child(badge_label),
                    )
                    .child(div().text_color(c.muted).child(meta)),
            )
            .child(body_blocks);
        let two_col = is_wide(&self.reader_width, READER_TWO_COL_REM, window);
        let rail_w = (self.reader_width.get() / window.rem_size() * 0.275).clamp(16., 26.);
        let rail = v_flex()
            .when(two_col, |r| {
                r.w(rems(rail_w))
                    .pl_5()
                    .border_l_1()
                    .border_color(c.hairline)
                    .flex_shrink_0()
            })
            .when(!two_col, |r| r.w_full())
            .gap_3()
            .children(toc_card)
            .child(about_card)
            .children(self.related_updates(entry, cx));
        let rail = if two_col && prep.headings.len() >= 2 {
            super::reader::sticky::pin(rail, &self.my_games_reader_scroll, "updates-rail")
        } else {
            rail.into_any_element()
        };

        reader_panel_shell(
            "news-my-games-reader-panel",
            self.reader_width.clone(),
            hero_box,
            reader_body_layout(two_col, rems(1.25), prose_col, rail, false),
            cx,
        )
    }
}

impl NewsSection {
    /// Keep related jumps inside the current scope and reveal the target in the feed.
    fn related_updates(
        &self,
        current: &irori_services_discover::GameNewsEntry,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        let c = UiColors::of(cx);
        let rows: Vec<_> = self
            .my_games
            .cached_filtered
            .iter()
            .filter_map(|&i| self.my_games.snapshot.entries.get(i).map(|e| (i, e)))
            .filter(|(_, e)| e.game_id == current.game_id && e.item.gid != current.item.gid)
            .take(3)
            .map(|(index, e)| {
                let gid = e.item.gid.clone();
                let title: gpui_kit::SharedString = e.item.title.clone().into();
                h_flex()
                    .id(super::widgets::eid(format!("related-{}", gid)))
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(c.hairline)
                    .py_2()
                    .text_sm()
                    .hover(move |el| el.text_color(c.primary))
                    .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                    .child(Icon::new(IconName::ChevronRight).small())
                    .tooltip(move |w, cx| plain_tooltip(title.clone(), w, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(pos) = this.my_games.cached_list_items.iter().position(|key| {
                            let super::my_games::FeedListItem::Group(i) = key else {
                                return false;
                            };
                            this.my_games.cached_rows.get(*i).is_some_and(|r| {
                                r.entry_idx == index || r.collapsed_siblings.contains(&index)
                            })
                        }) {
                            if let Some(super::my_games::FeedListItem::Group(i)) =
                                this.my_games.cached_list_items.get(pos)
                                && let Some(row) = this.my_games.cached_rows.get(*i)
                                && row.entry_idx != index
                            {
                                this.my_games.expanded_groups.insert(row.group_key.clone());
                            }
                            this.my_games.list_state.0.scroll_to_reveal_item(pos);
                        }
                        this.select_update_gid(&gid, window, cx);
                    }))
            })
            .collect();
        (!rows.is_empty()).then(|| {
            v_flex()
                .w_full()
                .gap_1()
                .pt_3()
                .border_t_1()
                .border_color(c.hairline)
                .child(
                    div()
                        .text_base()
                        .font_bold()
                        .child(t("manage.news.more_updates")),
                )
                .children(rows)
        })
    }
}
