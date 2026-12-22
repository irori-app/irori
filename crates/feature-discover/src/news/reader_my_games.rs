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
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, relative, rems,
};
use irori_core::{GameId, GameInfo, UpdateRequest};
use irori_services_discover::DiscoverServiceExt as _;
use irori_ui::components::{ArtImage, art_image};
use irori_ui::i18n::{t, t_args};
use irori_ui::rich_text::prepare_steam_news_cached;
use irori_ui::style::panel;
use irori_ui::surface::icon_halo;
use irori_ui::theme::UiColors;
use irori_ui::toast::Toast;
use irori_ui::{Route, backend, hooks, models, navigate};

use super::my_games::{format_date, store_chip_label};
use super::reader::{READER_RAIL_REM, render_about_game_card};
use super::widgets::{
    hero_ink, icon_btn, is_wide, join_meta, menu_item, open_original_btn, overlay_pill, pill_btn,
    reader_body_layout, reader_hero_banner, reader_panel_shell,
};
use super::{NewsSection, badge_style};
use crate::common::{backend_op, muted_sm, muted_xs, row_between};

const READER_TWO_COL_REM: f32 = 46.;

fn aggregate_game_stats(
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
        Toast::info(t_args("manage.news.muted_notice", &[("game", title)]))
            .action(move |_, _, cx| {
                let note = cx.entity().downgrade();
                let (id_r, v_r) = (id.clone(), view.clone());
                Button::new("news-undo-mute")
                    .xsmall()
                    .outline()
                    .rounded_full()
                    .icon(IconName::RotateCcw)
                    .label(t("manage.news.undo"))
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
        let store_label = store_chip_label(entry.store, entry.via_steam);
        let meta = join_meta(&[
            &date,
            &entry.item.author,
            badge_label.as_ref(),
            store_label.as_ref(),
        ]);

        let (game_info, playtime_mins, last_played) = aggregate_game_stats(cx, &entry.game_id);
        let is_playing = models(cx).statuses.read(cx).is_playing(&entry.game_id);
        let is_installed = game_info
            .as_ref()
            .map_or(entry.is_installed, |g| g.is_installed);
        let has_update = models(cx).library.read(cx).has_update(&entry.game_id);
        let (game_id, game_title) = (entry.game_id.clone(), entry.title.clone());

        let can_update =
            is_installed && has_update && backend(cx).store_manages_installs(game_id.runner);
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
        let (act_id, act_title) = (game_id.clone(), game_title.clone());
        let action_btn =
            pill_btn(btn_id, btn_icon, btn_label, btn_primary).on_click(move |_, window, cx| {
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
        let more_btn = icon_btn(
            "news-reader-more",
            IconName::Ellipsis,
            t("manage.news.more"),
        )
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
                t("manage.news.mark_unread"),
                Some(IconName::Newspaper),
                None,
                &view_more,
                move |this, _, cx| this.set_update_read(&gid_u, false, cx),
            ))
        });

        let hero_art = game_info
            .as_ref()
            .and_then(|g| g.hero_art())
            .map(|url| art_image(url, 960, false, cx));
        let has_hero_img = matches!(hero_art, Some(ArtImage::Ready(_)));
        let (hero_fg, hero_sub_fg) = hero_ink(has_hero_img, 0.80, cx);
        let nav_id = game_id.clone();
        let game_pill = overlay_pill(has_hero_img, cx)
            .id("news-reader-game-link")
            .cursor_pointer()
            .self_start()
            .font_semibold()
            .text_color(hero_fg)
            .child(Icon::new(IconName::Gamepad2).xsmall().text_color(hero_fg))
            .child(entry.title.clone())
            .on_click(move |_, _, cx| navigate(Route::Game(nav_id.clone()), cx));
        let actions = h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .pt_1()
            .child(action_btn)
            .children(open_btn)
            .child(more_btn);
        let hero_inner = v_flex()
            .p_5()
            .child(game_pill)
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
            .child(actions);

        let hero_box = reader_hero_banner(
            rems(11.5),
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
            .gap_4()
            .child(body_blocks)
            .child(
                row_between()
                    .pt_3()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(muted_xs(source_footer, cx)),
            );

        let two_col = is_wide(&self.reader_width, READER_TWO_COL_REM, window);
        let rail = v_flex()
            .when(two_col, |r| r.w(rems(READER_RAIL_REM)).flex_shrink_0())
            .when(!two_col, |r| r.w_full())
            .gap_3()
            .children(toc_card)
            .child(about_card)
            .into_any_element();

        reader_panel_shell(
            "news-my-games-reader-panel",
            self.reader_width.clone(),
            hero_box,
            reader_body_layout(two_col, rems(1.25), prose_col, rail, false),
            cx,
        )
    }
}
