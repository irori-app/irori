//! The page's Hero banner, action bar, sticky bar, and Drawer tools.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, StyledExt as _,
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, BoxShadow, Context, Hsla, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement, SharedString, Styled, StyledImage as _, Window, canvas, div, linear_color_stop,
    linear_gradient, point, px, rems,
};
use irori_core::GameInfo;
use irori_services::userdata::MAX_RATING;
use irori_ui::art::physical_art_for_game;
use irori_ui::components::{
    ArtImage, CAPSULE_RADIUS as PILL, GameCover, LogoMediaHooks, StoreLogo, art_image, art_img,
    art_logo_image, art_logo_tone, logo_backdrop_for, logo_with_media_custom,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, art_tint, legible};
use irori_ui::theme::UiColors;
use irori_ui::{backend, models};

mod composition;
use super::GamePage;
use super::ui::{between_row, fill_layer, pill_shell, trunc_sm, xs};
use crate::state::PrimaryAction;
use crate::{ops, saves};

const STICKY_DROP_PX: f32 = 6.0;
const HEADER_GENRES: usize = 3;
const HERO_BANNER_WIDTH: u32 = 960;
const HERO_COMPACT_REM: f32 = 45.;

/// Store or emulated system display name for hero/drawer pills.
pub(super) fn store_display_name(game: &GameInfo) -> SharedString {
    game.system
        .as_deref()
        .and_then(irori_engines::systems::get)
        .map_or_else(
            || irori_ui::i18n::runner_name(game.runner_ref()),
            |s| s.name.clone().into(),
        )
}

/// "Rate 3 stars", for a star button and the rating menu.
pub(super) fn rate_label(stars: u8) -> SharedString {
    let key = if stars == 1 {
        "game.rating.rate_one"
    } else {
        "game.rating.rate_other"
    };
    t_args(key, &[("count", &stars.to_string())])
}

fn hero_icon_button(
    id: &'static str,
    icon: Icon,
    label: SharedString,
    tip: Option<SharedString>,
) -> Button {
    Button::new(id)
        .outline()
        .rounded(PILL)
        .icon(icon)
        .accessibility_label(label)
        .when_some(tip, |btn, tip| btn.tooltip(tip))
}

fn tool_icon_btn(id: &'static str, icon: IconName, key: &'static str) -> Button {
    let label = t(key);
    hero_icon_button(id, Icon::new(icon), label.clone(), Some(label))
}

impl GamePage {
    /// The colour of the game's backdrop art, once known.
    fn art_tint(&self, game: &GameInfo, cx: &mut Context<Self>) -> Option<Hsla> {
        let url = game.hero_art().or_else(|| game.wide_cover_art())?;
        irori_ui::art::ambient(url, cx).map(|a| art_tint(a.rgb, cx))
    }

    fn render_hero_heading(
        &self,
        game: &GameInfo,
        logo_h: f32,
        tight: bool,
        is_dark: bool,
        show_hero_logos: bool,
        cx: &mut App,
    ) -> AnyElement {
        let logo_url = show_hero_logos
            .then(|| game.art_logo.as_deref().filter(|l| !l.is_empty()))
            .flatten();
        let ready_logo = logo_url.and_then(|u| match art_logo_image(u, 720, true, cx) {
            ArtImage::Ready(logo) => Some((u, logo)),
            ArtImage::Loading | ArtImage::Missing => None,
        });
        match ready_logo {
            Some((url, logo)) => {
                let media = physical_art_for_game(game, 320, cx);
                let backdrop = logo_backdrop_for(art_logo_tone(url, cx), is_dark);
                div()
                    .debug_selector(|| "game-hero-logo".into())
                    .w_full()
                    .child(logo_with_media_custom(
                        logo,
                        media,
                        logo_h,
                        24.,
                        false,
                        Some(&self.image_cache),
                        LogoMediaHooks {
                            backdrop,
                            ..Default::default()
                        },
                    ))
                    .into_any_element()
            }
            None => {
                let (ts, lh) = if tight { (1.75, 2.05) } else { (2.35, 2.65) };
                div()
                    .debug_selector(|| "game-hero-title".into())
                    .text_size(rems(ts))
                    .line_height(rems(lh))
                    .font_extrabold()
                    .text_color(self.ink.text)
                    .line_clamp(2)
                    .child(game.title.clone())
                    .into_any_element()
            }
        }
    }

    fn hero_sizes(page_rem: f32, compact: bool, is_focus: bool) -> (f32, f32) {
        if compact {
            (6.0, 3.5)
        } else if is_focus {
            (6.0, 4.75)
        } else if page_rem >= super::ULTRAWIDE_REM {
            (9.25, 5.5)
        } else {
            (8.75, 5.25)
        }
    }

    fn page_cover(
        &self,
        game: &Arc<GameInfo>,
        is_dark: bool,
        cover_w: f32,
        shared: bool,
        cx: &mut App,
    ) -> Option<gpui_kit::Div> {
        let cover_edge = if is_dark {
            gpui_kit::white().opacity(0.14)
        } else {
            gpui_kit::black().opacity(0.08)
        };
        (self.panel != Some(super::GamePanel::Focus)).then(|| {
            // Explicit scene boxes must keep their allotted width.
            let (cw, ch) = irori_ui::components::standalone_cover_size(
                game,
                cover_w,
                if shared { cover_w } else { cover_w * 1.45 },
                cover_w * 1.5,
                cx,
            );
            div()
                .w(rems(cw))
                .flex_shrink_0()
                .rounded(rems(0.85))
                .overflow_hidden()
                .shadow_lg()
                .border_1()
                .border_color(cover_edge)
                .child(
                    GameCover::new(game.clone())
                        .desktop("game", cx)
                        .when(shared, |el| el.shared(true))
                        .width(rems(cw))
                        .when(game.runner() == irori_core::Runner::Emulation, |c| {
                            c.height(rems(ch))
                        })
                        .animated_active(true),
                )
        })
    }

    fn hero_action_row(&mut self, game: &Arc<GameInfo>, cx: &mut Context<Self>) -> AnyElement {
        let primary = self
            .primary_action(cx)
            .filter(|a| *a != PrimaryAction::ReadOnly)
            .map(|action| {
                let glow = matches!(action, PrimaryAction::Play)
                    .then(|| self.art_tint(game, cx))
                    .flatten();
                let keep_size = matches!(action, PrimaryAction::Play | PrimaryAction::Install);
                div()
                    .debug_selector(|| "game-primary-action".into())
                    .when(keep_size, |d| d.flex_shrink_0())
                    .rounded(PILL)
                    .when_some(glow, |d, tint| {
                        d.shadow(vec![BoxShadow {
                            color: tint.opacity(0.42),
                            offset: point(px(0.), px(4.)),
                            blur_radius: px(22.),
                            spread_radius: px(0.),
                            inset: false,
                        }])
                    })
                    .child(self.render_primary(action, game, false, cx))
            });
        let tools = self.render_tools(game, cx);
        let account_pill =
            self.render_account_switcher_pill(game, "hero-account-picker", false, cx);
        use irori_ui::pack_theme::regions::Align;
        let alignment = self.layout.map(|p| p.align);
        h_flex()
            .when(alignment == Some(Align::Center), |row| row.justify_center())
            .when(alignment == Some(Align::End), |row| row.justify_end())
            .id("game-action-bar")
            .w_full()
            .pt_1()
            .items_center()
            .gap_2p5()
            .flex_wrap()
            .children(primary)
            .children(account_pill)
            .child(tools)
            .into_any_element()
    }

    /// Full-bleed Hero banner with fluid adaptive content, action bar, and KPI strip.
    pub(super) fn render_header(
        &mut self,
        game: &Arc<GameInfo>,
        flow: Option<&irori_ui::pack_theme::scenes::geometry::GameFlow<'_>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = self.ink;
        let is_dark = cx.theme().mode.is_dark();
        let c = UiColors::of(cx);
        let page_rem = self
            .header_rem
            .or_else(|| self.page_rem(window))
            .unwrap_or(super::PAGE_DEFAULT_WIDTH_REM);
        let compact = page_rem < HERO_COMPACT_REM;
        let is_focus = self.panel == Some(super::GamePanel::Focus);
        let tight = compact || is_focus;
        let (cover_w, logo_h) = Self::hero_sizes(page_rem, compact, is_focus);
        let (hero_strength, show_hero_logos, media) = {
            let ui = &models(cx).settings.read(cx).app.ui;
            (
                ui.hero_banner_strength,
                ui.show_hero_logos,
                irori_ui::pack_theme::media::hero(ui, cx),
            )
        };
        let banner_style = banner_style::hero_banner_style(is_dark, hero_strength)
            .filter(|_| !media.hidden && self.layout.is_none_or(|p| p.banner))
            .map(|mut s| {
                s.media = media;
                s.opacity *= 1. - media.dim;
                s
            });
        let banner_url = (banner_style.is_some() && !irori_ui::theme::reduce_transparency(cx))
            .then(|| game.hero_art().or_else(|| game.wide_cover_art()))
            .flatten();
        let banner_art = banner_url.and_then(|u| {
            if let Some(blur) = media.blur {
                return irori_ui::art::ambient_with_blur(u, blur, cx)
                    .map(|a| (u, gpui_kit::img(a.backdrop.clone())));
            }
            match art_image(u, HERO_BANNER_WIDTH, false, cx) {
                ArtImage::Ready(i) => Some((u, i)),
                ArtImage::Loading | ArtImage::Missing => None,
            }
        });
        let separate_logo = flow.is_some_and(|f| {
            f.plan
                .nodes
                .iter()
                .any(|n| n.kind == irori_ui::pack_theme::scenes::Kind::Logo)
        });
        let heading = self.render_hero_heading(
            game,
            logo_h,
            tight,
            is_dark,
            show_hero_logos && !separate_logo,
            cx,
        );
        let store = store_display_name(game);
        let top_left = match self.panel {
            Some(_) => open_page_button(&self.id),
            None => back_button(cx),
        }
        .outline()
        .small()
        .rounded(PILL);
        let top_right = self.render_hero_store_pill(game, &store, cx);
        let act = self.hero_action_row(game, cx);
        let (measure, scroll) = (Rc::clone(&self.header_height), self.scroll.clone());
        let marker = canvas(
            move |b, _, _| measure.set(b.bottom() - scroll.bounds().top() - scroll.offset().y),
            |_, _, _, _| {},
        )
        .w_full()
        .h(px(0.));
        let status = self.render_status_line(game, cx);
        let (_, stars) = self.rating_stars("hero-rating-star", &[ink.panel], cx);
        let rating = pill_shell(ink.panel, c.hairline)
            .id("hero-rating-pill")
            .debug_selector(|| "hero-rating-pill".into())
            .aria_label(t("game.rating.label"))
            .px_2p5()
            .py_1()
            .child(stars);
        let cinema = self
            .layout
            .is_some_and(|p| p.header == super::Header::Cinema);
        let has_art = banner_art.is_some();
        let cover = if flow.is_some() || (cinema && has_art) {
            None
        } else {
            self.page_cover(game, is_dark, cover_w, false, cx)
        };
        use irori_ui::pack_theme::regions::Align;
        let alignment = self.layout.map(|p| p.align);
        let top = between_row().gap_3().flex_wrap().child(top_left).child(
            h_flex()
                .items_center()
                .gap_2()
                .flex_wrap()
                .child(rating)
                .child(top_right),
        );
        let mut root = div()
            .id("game-header")
            .debug_selector(|| "game-hero-banner".into())
            .relative()
            .w_full()
            .overflow_hidden();
        if let (Some((url, img)), Some(style)) = (banner_art, banner_style) {
            root = self.attach_hero_banner(root, url, img, style, c.bg, cx);
        }
        if let Some(flow) = flow {
            let parts = composition::Parts {
                title: Some(
                    v_flex()
                        .child(heading)
                        .children(self.render_hero_badge_row(game, cx))
                        .into_any_element(),
                ),
                actions: Some(
                    v_flex()
                        .child(act)
                        .child(marker)
                        .children(status)
                        .into_any_element(),
                ),
                banner: Some(root.size_full().into_any_element()),
            };
            let content = self.composed_game(flow, game, parts, window, cx);
            return v_flex()
                .id("game-composition")
                .w_full()
                .gap_3()
                .child(div().px_4().pt_3().child(top))
                .child(content)
                .context_menu(self.page_menu_builder(game, false, cx))
                .into_any_element();
        }
        let cover =
            cover.map(|el| composition::native_cover(el, game, cover_w, has_art, window, cx));
        let vertical = page_rem < 32. || self.header_rem.is_some();
        let id_col = v_flex()
            .when_else(vertical, |v| v.w_full(), |v| v.flex_1())
            .when(alignment == Some(Align::Center), |col| col.items_center())
            .when(alignment == Some(Align::End), |col| col.items_end())
            .min_w_0()
            .gap_2p5()
            .child(heading)
            .children(self.render_hero_badge_row(game, cx))
            .child(act)
            .child(marker)
            .children(status);
        let main_row = if vertical {
            v_flex().items_start().gap_3()
        } else {
            h_flex()
                .items_end()
                .gap(rems(if tight { 1.0 } else { 1.5 }))
        }
        .w_full()
        .when(vertical && alignment == Some(Align::Center), |row| {
            row.items_center()
        })
        .when(vertical && alignment == Some(Align::End), |row| {
            row.items_end()
        })
        .children(cover)
        .child(id_col);
        let pad_x = if tight {
            1.0
        } else {
            super::page_pad_x_rem(page_rem)
        };
        let inner = v_flex()
            .relative()
            .w_full()
            .min_w_0()
            .gap_3()
            .px(rems(pad_x))
            .when_else(tight, |d| d.pt_2().pb_3(), |d| d.pt_4().pb_6())
            .child(top)
            .when(cinema && has_art && !compact, |v| v.gap(rems(5.)))
            .child(main_row);
        root.child(inner)
            .context_menu(self.page_menu_builder(game, false, cx))
            .into_any_element()
    }

    fn render_hero_store_pill(
        &self,
        game: &GameInfo,
        store: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if irori_ui_dialogs::copies::of(&self.id, cx).len() >= 2 {
            return self.render_store_line(store, cx);
        }
        let mark = StoreLogo::of_runner(&game.runner()).map(|logo| logo.icon().xsmall());
        pill_shell(self.ink.panel, irori_ui::surface::hairline_color(cx))
            .gap_1p5()
            .px_3()
            .py_1()
            .text_xs()
            .font_bold()
            .text_color(self.ink.text)
            .children(mark)
            .child(SharedString::from(store.to_uppercase()))
            .into_any_element()
    }

    /// "Feb 25, 2022 · Windows, Linux · Role-playing · Adventure".
    pub(super) fn render_meta_line(&self, game: &GameInfo, cx: &gpui_kit::App) -> Option<String> {
        let date = self.release_date(game);
        let platforms = match &game.install {
            Some(install) if game.is_installed => {
                Some(crate::i18n::platform_label(install.platform).to_string())
            }
            _ => Some(
                crate::install::installable_platforms(game)
                    .iter()
                    .map(|p| crate::i18n::platform_label(*p).to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        }
        .filter(|p| {
            !p.is_empty()
                && game.runner() != irori_core::Runner::Emulation
                && !game.runner().is_read_only()
        });
        let genres = self.shown_genres(game, cx);
        let parts: Vec<String> = date
            .into_iter()
            .chain(platforms)
            .chain(genres.into_iter().take(HEADER_GENRES))
            .collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    fn settings_button(&self, id: &'static str, with_tooltip: bool) -> Option<Button> {
        let section = ops::settings_section(&self.id)?;
        let sid = self.id.clone();
        let label = t("game.hero.settings");
        Some(
            hero_icon_button(
                id,
                Icon::new(IconName::Settings2),
                label.clone(),
                with_tooltip.then_some(label),
            )
            .on_click(move |_, _, cx| ops::open_settings(&sid, section, cx)),
        )
    }

    fn render_favourite_button(
        &self,
        id: &'static str,
        with_tooltip: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        let fav = models(cx).library.read(cx).is_favourite(&self.id);
        let c = UiColors::of(cx);
        let fav_color = legible(c.warning, &[c.secondary], ICON_CONTRAST, cx);
        let label = t(if fav {
            "game.hero.favourite"
        } else {
            "game.hero.add_favourite"
        });
        let icon = if fav {
            Icon::new(IconName::StarFill).text_color(fav_color)
        } else {
            Icon::new(IconName::Star)
        };
        hero_icon_button(id, icon, label.clone(), with_tooltip.then_some(label))
            .selected(fav)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_favourite(cx)))
    }

    /// Favourite, settings, cloud saves, save backups and more actions,
    /// grouped so they never strand one behind the primary button.
    pub(super) fn render_tools(&self, game: &Arc<GameInfo>, cx: &mut Context<Self>) -> AnyElement {
        let id = Arc::new(self.id.clone());
        let store_supports = backend(cx)
            .store(&self.id.runner)
            .is_some_and(|s| s.supports_cloud_saves());
        let cloud = saves::CloudSupport::of(game, store_supports);
        let show_left_off = self.panel != Some(super::GamePanel::Drawer);
        let has_note = models(cx)
            .library
            .read(cx)
            .user
            .left_off
            .contains_key(&self.id.key());
        let lo_title = game.title.clone();
        h_flex()
            .gap_2()
            .items_center()
            .flex_wrap()
            .child(irori_ui::play_status::button(
                "game-play-status",
                &self.id,
                cx,
            ))
            .child(self.render_favourite_button("game-favourite", true, cx))
            .children(self.settings_button("game-settings", true))
            .when(cloud.offers_sheet(), |row| {
                let saves_id = Arc::clone(&id);
                let tooltip = SharedString::from(
                    cloud
                        .explanation(game)
                        .unwrap_or_else(|| t("game.hero.cloud_saves").to_string()),
                );
                row.child(
                    hero_icon_button(
                        "game-cloud-saves",
                        Icon::new(IconName::Cloud),
                        t("game.hero.cloud_saves"),
                        Some(tooltip),
                    )
                    .disabled(cloud != saves::CloudSupport::Supported)
                    .on_click(move |_, window, cx| {
                        saves::open_cloud_saves_sheet((*saves_id).clone(), window, cx)
                    }),
                )
            })
            .when(irori_ui::save_backups::offers_backups(game), |row| {
                let backup_id = Arc::clone(&id);
                row.child(
                    tool_icon_btn(
                        "game-save-backups",
                        IconName::DatabaseBackup,
                        "game.hero.save_backups",
                    )
                    .on_click(move |_, window, cx| {
                        irori_ui::save_backups::open_save_backups_sheet(
                            (*backup_id).clone(),
                            window,
                            cx,
                        )
                    }),
                )
            })
            .when(show_left_off, |row| {
                let lo_id = Arc::clone(&id);
                row.child(
                    Button::new("game-left-off")
                        .outline()
                        .small()
                        .rounded(PILL)
                        .selected(has_note)
                        .icon(IconName::Bookmark)
                        .label(t("game.left_off.button_short"))
                        .tooltip(t(if has_note {
                            "game.left_off.edit"
                        } else {
                            "game.left_off.title"
                        }))
                        .on_click(move |_, w, cx| {
                            irori_ui_dialogs::journal::open_left_off_editor(
                                (*lo_id).clone(),
                                &lo_title,
                                w,
                                cx,
                            );
                        }),
                )
            })
            .when(!self.primary_hosts_game_menu(cx), |row| {
                let btn = tool_icon_btn("game-more", IconName::Ellipsis, "game.hero.more_actions");
                row.child(self.more_menu_trigger(btn, game, cx))
            })
            .into_any_element()
    }

    /// Interactive 5-star row shared by the KPI strip and Drawer.
    pub(super) fn rating_stars(
        &self,
        prefix: &'static str,
        surfaces: &[Hsla],
        cx: &Context<Self>,
    ) -> (u8, AnyElement) {
        let current = models(cx).library.read(cx).rating(&self.id).unwrap_or(0);
        let c = UiColors::of(cx);
        let lit = legible(c.warning, surfaces, ICON_CONTRAST, cx);
        let unlit = legible(c.muted, surfaces, ICON_CONTRAST, cx);
        let id = Arc::new(self.id.clone());
        let stars = (1..=MAX_RATING).map(move |stars| {
            let (on, id) = (stars <= current, Arc::clone(&id));
            Button::new((prefix, stars as usize))
                .ghost()
                .xsmall()
                .icon(
                    Icon::new(if on {
                        IconName::StarFill
                    } else {
                        IconName::Star
                    })
                    .text_color(if on { lit } else { unlit }),
                )
                .accessibility_label(rate_label(stars))
                .tooltip(if stars == current {
                    t("game.rating.clear")
                } else {
                    rate_label(stars)
                })
                .on_click(move |_, _, cx| {
                    ops::set_rating(&id, (stars != current).then_some(stars), cx);
                })
        });
        (
            current,
            h_flex().gap_0p5().children(stars).into_any_element(),
        )
    }

    /// Slim bar pinned to the top once the hero action bar scrolls away.
    pub(super) fn render_sticky_bar(
        &mut self,
        game: &Arc<GameInfo>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let primary = self
            .primary_action(cx)
            .filter(|a| *a != PrimaryAction::ReadOnly)
            .map(|action| match action {
                PrimaryAction::Play => self.render_primary_pill(
                    IconName::Play,
                    t("game.action.play"),
                    false,
                    true,
                    Self::action_colors(game, cx),
                    cx,
                ),
                other => self.render_primary(other, game, false, cx),
            });
        let thumb = game.cover_art().and_then(|u| art_img(u, 96, false, cx));
        let c = UiColors::of(cx);
        let sub = self.sticky_subtitle(game, cx);
        let fav_btn = self.render_favourite_button("sticky-favourite", false, cx);
        let meta = v_flex()
            .flex_1()
            .min_w_0()
            .child(trunc_sm(game.title.clone(), c.fg).font_semibold())
            .children(sub);
        let acts = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .child(fav_btn)
            .children(self.settings_button("sticky-settings", false))
            .children(primary);
        let page_rem = self
            .page_rem(window)
            .unwrap_or(super::PAGE_DEFAULT_WIDTH_REM);
        let inner = h_flex()
            .w_full()
            .px(rems(super::page_pad_x_rem(page_rem)))
            .py_2()
            .items_center()
            .gap_3()
            .when_some(thumb, |row, img| {
                row.child(
                    img.image_cache(&self.image_cache)
                        .flex_shrink_0()
                        .h(rems(2.75))
                        .w(rems(1.85))
                        .rounded_sm()
                        .border_1()
                        .border_color(c.border)
                        .object_fit(ObjectFit::Cover),
                )
            })
            .child(meta)
            .child(acts);
        let bar = div()
            .id("game-sticky-bar")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bg(c.bg)
            .border_b_1()
            .border_color(c.border)
            .shadow_md()
            .child(inner);
        irori_ui::motion::drop_in("game-sticky-bar-in", bar, STICKY_DROP_PX)
    }

    fn sticky_subtitle(&self, game: &GameInfo, cx: &Context<Self>) -> Option<AnyElement> {
        let c = UiColors::of(cx);
        let sep = || xs("·", c.muted);
        let row = h_flex()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .overflow_hidden()
            .text_xs()
            .text_color(c.muted)
            .child(div().flex_shrink_0().child(store_display_name(game)))
            .when_some(
                super::compat::show_compat_ratings(cx)
                    .then(|| self.hero_compat().protondb_tier)
                    .flatten(),
                |row, tier| {
                    let fg = super::compat::protondb_tier_fg(tier, c.bg, cx);
                    row.child(sep()).child(
                        h_flex()
                            .id("sticky-badge-protondb")
                            .debug_selector(|| "sticky-badge-protondb".into())
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .text_color(fg)
                            .child(irori_ui::components::protondb_icon().size(rems(0.75)))
                            .child(super::compat::tier_label(tier)),
                    )
                },
            )
            .when_some(self.install_size_badge(game), |row, size| {
                row.child(sep())
                    .child(div().min_w_0().truncate().child(size))
            });
        Some(row.into_any_element())
    }

    pub(super) fn store_url(&self, game: &GameInfo) -> Option<String> {
        self.extra
            .ready()
            .and_then(|e| e.store_url.clone())
            .or_else(|| game.store_url.clone())
    }
}

mod actions;
mod banner_style;
use actions::back_button;
pub(super) use actions::open_page_button;

#[cfg(test)]
#[path = "hero/logo_banner_tests.rs"]
mod logo_banner_tests;
